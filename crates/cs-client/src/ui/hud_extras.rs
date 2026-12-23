//! Additional authentic CS 1.6 HUD modules driven by Protocol 48 user messages:
//! - Map overviews (`overviews/<map>.txt` + `overviews/<map>.bmp` green chromakey), drawn from the
//!   map cameras of [`crate::overview`]
//! - Target status bar (`StatusText` / `StatusValue` + `hud_centerid`)
//! - Directional `Damage` chevrons + left-margin `dmg_*` hazard icons
//! - `titles.txt` / `HudText` / `HudTextArgs` + `TE_TEXTMESSAGE` AMX HUD/DHUD FX (`0` fade, `1` flicker, `2` typewriter)

use std::collections::BTreeMap;

use cs_assets::scheme::{LocalizationTable, load_overview_image_rgba};
use cs_assets::spr::GoldSrcSprite;
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{OverviewSpec, TitlesTable};
use cs_clientcore::HudState;
use cs_clientcore::hud::DamageState;
use egui::{Color32, Pos2, Rect, Stroke, TextureHandle, Vec2};
use glam::Vec3;

use crate::overview::{
    Hider, MapFrame, MapGround, MapProjection, MapSprite, MapView, Patch, cone_patch, icon_patch,
    layer_patches, line_patches, name_anchor,
};
use crate::render::scene::angle_vectors;
use crate::ui::vgui2::{VguiRuntime, VguiTextDrawOpts};

/// Damage bitflags (`const.h` / ReGameDLL `DMG_*`).
pub const DMG_CRUSH: u32 = 1 << 0;
pub const DMG_BURN: u32 = 1 << 3;
pub const DMG_FREEZE: u32 = 1 << 4;
pub const DMG_SHOCK: u32 = 1 << 8;
pub const DMG_DROWN: u32 = 1 << 14;
pub const DMG_NERVEGAS: u32 = 1 << 16;
pub const DMG_POISON: u32 = 1 << 17;
pub const DMG_RADIATION: u32 = 1 << 18;
pub const DMG_ACID: u32 = 1 << 20;
pub const DMG_SLOWBURN: u32 = 1 << 21;
pub const DMG_SLOWFREEZE: u32 = 1 << 22;

#[derive(Clone)]
pub struct OverviewMapTex {
    pub spec: OverviewSpec,
    pub texture: TextureHandle,
}

impl OverviewMapTex {
    pub fn load(ctx: &egui::Context, vfs: &cs_vfs::Vfs, map_name: &str) -> Option<Self> {
        let spec = OverviewSpec::load(vfs, map_name)?;
        if spec.image.is_empty() {
            return None;
        }
        let img = load_overview_image_rgba(vfs, &spec.image).ok()?;
        let col = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.rgba,
        );
        let texture = ctx.load_texture(
            format!("cs16_overview_{map_name}"),
            col,
            egui::TextureOptions::LINEAR,
        );
        Some(Self { spec, texture })
    }
}

/// The sprites on the overview map (`CHudSpectator::VidInit`).
#[derive(Clone)]
pub struct MapSprites {
    icons: BTreeMap<MapSprite, TextureHandle>,
    /// The ground of a map without a picture.
    tile: Option<TextureHandle>,
    line: Option<TextureHandle>,
    cone: Option<TextureHandle>,
}

impl MapSprites {
    pub fn load(ctx: &egui::Context, vfs: &cs_vfs::Vfs) -> Self {
        let load = |path: &str, additive: bool| {
            let sprite = GoldSrcSprite::load(vfs, path).ok()?;
            let frame = sprite.frames.into_iter().next()?;
            let mut rgba = frame.rgba;
            if additive {
                // The blend adds the colour as it is.
                rgba.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|p| p[3] = 255);
            }
            let size = [frame.width as usize, frame.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
            // Sprites repeat at their edges (`0x1023ba60`).
            let options = egui::TextureOptions::LINEAR_REPEAT;
            Some(ctx.load_texture(format!("map_{path}"), image, options))
        };
        Self {
            icons: MapSprite::ALL
                .into_iter()
                .filter_map(|s| Some((s, load(s.path(), false)?)))
                .collect(),
            tile: load("sprites/tile.spr", false),
            line: load("sprites/laserbeam.spr", true),
            cone: load("sprites/camera.spr", true),
        }
    }
}

/// Where the overview map is drawn and with which lens.
#[derive(Debug, Clone, Copy)]
pub struct MapScreen<'a> {
    pub rect: Rect,
    /// Width over height of the whole screen, also for the map in the inset.
    pub screen_aspect: f32,
    pub fov: f32,
    pub aspect_mode: &'a str,
    pub widescreen_yfov: bool,
}

impl MapScreen<'_> {
    fn projection(&self, view: MapView) -> MapProjection {
        let r = self.rect;
        MapProjection::new(
            view,
            [r.left(), r.top(), r.width(), r.height()],
            self.fov,
            self.aspect_mode,
            self.widescreen_yfov,
        )
    }
}

/// The largest error in pixels of a texture on the map.
const MAP_TOLERANCE: f32 = 0.1;

fn paint_patches(
    painter: &egui::Painter,
    projection: &MapProjection,
    texture: &TextureHandle,
    color: Color32,
    patches: &[Patch],
    ground: Option<f32>,
    hiders: &[Hider],
) {
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for patch in patches {
        for (pos, uv, shade) in projection.triangles(patch, ground, hiders, MAP_TOLERANCE) {
            mesh.indices.push(mesh.vertices.len() as u32);
            // With the border comes less of the colour and less alpha, and the blend then takes
            // the alpha times that colour.
            let [r, g, b, a] = color.to_array();
            let part = |v: u8, by: f32| (f32::from(v) * by).round() as u8;
            let squared = shade * shade;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos.into(),
                uv: uv.into(),
                color: Color32::from_rgba_premultiplied(
                    part(r, squared),
                    part(g, squared),
                    part(b, squared),
                    part(a, shade),
                ),
            });
        }
    }
    if !mesh.is_empty() {
        painter.add(mesh);
    }
}

/// The overview map as `view` sees it: the ground, the icons in the order of the list, each
/// player's with the line below it, and the camera cone (`client.dll` `0x10056240`, `0x10055750`).
/// What lies below the ground is hidden from above, as by retail's depth test. The icons are in the
/// depth buffer too, but only up to the first player's: the line turns the writing off
/// (`hw.dll` `0x101fb100`), and from there on a later one is always on top.
pub fn draw_map(
    painter: &egui::Painter,
    view: MapView,
    frame: &MapFrame,
    spec: &OverviewSpec,
    picture: Option<&TextureHandle>,
    sprites: &MapSprites,
    screen: &MapScreen<'_>,
) {
    let painter = painter.with_clip_rect(screen.rect);
    let projection = screen.projection(view);
    let scale = view.scale;
    let height = spec.height * scale;
    let ground = (view.eye.z > height).then_some(height);
    if let Some(texture) = picture.or(sprites.tile.as_ref()) {
        let ground = match picture {
            Some(picture) => MapGround::Picture(picture.size().map(|s| s as u32)),
            None => MapGround::Tile,
        };
        let patches = layer_patches(spec, screen.screen_aspect, scale, ground);
        paint_patches(
            &painter,
            &projection,
            texture,
            Color32::WHITE,
            &patches,
            None,
            &[],
        );
    }
    // Added to the picture: the colour with no alpha.
    let orange = |brightness: f32| {
        let c = |v: f32| (v * brightness * 255.0).round() as u8;
        Color32::from_rgba_premultiplied(c(1.0), c(0.627_45), 0, 0)
    };
    let mut hiders = Vec::new();
    let paint = |texture: &TextureHandle, color: Color32, patches: &[Patch], hiders: &[Hider]| {
        paint_patches(
            &painter,
            &projection,
            texture,
            color,
            patches,
            ground,
            hiders,
        );
    };
    let mut writes_depth = true;
    for icon in &frame.icons {
        let Some(texture) = sprites.icons.get(&icon.sprite) else {
            continue;
        };
        let quad = icon_patch(icon, scale);
        paint(
            texture,
            Color32::WHITE,
            std::slice::from_ref(&quad),
            &hiders,
        );
        if writes_depth {
            hiders.extend(Hider::new(view.eye, &quad));
        }
        if icon.player.is_some() {
            writes_depth = false;
            if let Some(texture) = &sprites.line {
                let line = line_patches(icon, scale, height);
                paint(texture, orange(0.3), &line, &hiders);
            }
        }
    }
    if let (Some((at, yaw)), Some(texture)) = (frame.cone, &sprites.cone) {
        paint(texture, orange(1.0), &[cone_patch(at, yaw, scale)], &hiders);
    }
}

/// The colour of a player's name on the map (`0x10048180`).
fn map_name_color(team: Option<&str>) -> Color32 {
    match team {
        Some("TERRORIST") => Color32::from_rgb(255, 64, 64),
        Some("CT") => Color32::from_rgb(153, 204, 255),
        _ => Color32::from_rgb(204, 204, 204),
    }
}

/// The names below the player icons of the main map (`0x100552d0`), but not over the `inset`.
#[allow(clippy::too_many_arguments)]
pub fn draw_map_names(
    painter: &egui::Painter,
    view: MapView,
    frame: &MapFrame,
    screen: &MapScreen<'_>,
    inset: Option<Rect>,
    names: &BTreeMap<u8, String>,
    hud: &HudState,
    runtime: &mut VguiRuntime,
    vfs: Option<&cs_vfs::Vfs>,
) {
    let projection = screen.projection(view);
    let scale = view.scale;
    let screen_h = screen.rect.height().round().max(480.0) as u32;
    // One name for a player who is on the map twice, as a skull and alive again.
    let players: BTreeMap<u8, _> = frame
        .icons
        .iter()
        .filter_map(|i| Some((u8::try_from(i.player?).ok()?, i)))
        .collect();
    for (number, icon) in players {
        let Some(name) = number.checked_sub(1).and_then(|slot| names.get(&slot)) else {
            continue;
        };
        let Some([x, y]) = name_anchor(&projection, icon, scale) else {
            continue;
        };
        if inset.is_some_and(|r| x > r.left() && y > r.top() && x < r.right() && y < r.bottom()) {
            continue;
        }
        let pos = Pos2::new((x - 3.0 * name.len() as f32).trunc(), y.trunc());
        let team = hud.players.get(&number).map(|p| p.team.as_str());
        runtime.font_atlas.paint_text(
            painter,
            painter.ctx(),
            vfs,
            &runtime.tracker_scheme.fonts,
            "tracker",
            "EngineFont",
            screen_h,
            Rect::from_min_size(pos, Vec2::new(512.0, 32.0)),
            name,
            map_name_color(team),
            VguiTextDrawOpts {
                align: TextAlignment::NorthWest,
                process_hotkey: false,
                proportional_scale: false,
            },
        );
    }
}

/// The `PAUSED` picture of `gfx.wad` that the engine's `SCR_DrawPause` draws while the server is
/// paused (`cl.paused`, `svc_setpause`).
#[derive(Clone)]
pub struct PausedPlaque {
    pub texture: TextureHandle,
    pub size: [usize; 2],
}

impl PausedPlaque {
    /// Reads `gfx.wad` and uploads its `PAUSED` picture. `None` when the game files have none.
    pub fn load(ctx: &egui::Context, vfs: &cs_vfs::Vfs) -> Option<Self> {
        let wad = cs_assets::wad::WadArchive::parse(vfs.read_bytes("gfx.wad").ok()?).ok()?;
        let pic = wad.decode_pic("PAUSED").ok()??;
        let size = [pic.width as usize, pic.height as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &pic.rgba);
        let texture = ctx.load_texture("cs16_paused", image, egui::TextureOptions::NEAREST);
        Some(Self { texture, size })
    }

    /// Where the picture goes on a screen of `screen`: the middle, 24 pixels above the
    /// vertical centre (`Draw_Pic((width - w) / 2, (height - 48 - h) / 2)`).
    pub fn rect(&self, screen: Rect) -> Rect {
        let (w, h) = (self.size[0] as f32, self.size[1] as f32);
        let min = Pos2::new(
            (screen.min.x + (screen.width() - w) * 0.5).floor(),
            (screen.min.y + (screen.height() - 48.0 - h) * 0.5).floor(),
        );
        Rect::from_min_size(min, Vec2::new(w, h))
    }

    /// `SCR_DrawPause`: draws the picture over `screen` through `painter`.
    pub fn paint(&self, painter: &egui::Painter, screen: Rect) {
        painter.image(
            self.texture.id(),
            self.rect(screen),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// Format GoldSrc `StatusText` (e.g. `"1 %c1: %p2\n2 %h: %i3%%"` or `"1 : %p2\n2 : Health: %i1%%"`)
/// using `StatusValue` indices.
///
/// Returns `(color_kind, formatted_text)` where `color_kind` is:
/// - `1`: CT target (`[153, 204, 255]`)
/// - `2`: Terrorist target (`[255, 64, 64]`)
/// - `3`: Hostage (`[100, 230, 100]`)
/// - `4`: VIP target (`[255, 220, 60]`)
/// - `0`: fallback HUD amber
pub fn format_status_bar(
    state: &HudState,
    names: &BTreeMap<u8, String>,
    loc: Option<&LocalizationTable>,
) -> Option<(u8, String)> {
    let (_, raw_fmt) = state.status_text.iter().next()?;
    let resolved_fmt = if raw_fmt.contains('#')
        && let Some(l) = loc
    {
        l.resolve_inline(raw_fmt, None)
    } else {
        raw_fmt.clone()
    };
    let trimmed = resolved_fmt.trim();
    if trimmed.is_empty() {
        return None;
    }
    let resolve_lbl = |key: &'static str, fallback: &'static str| -> &str {
        match loc.map(|l| l.resolve(key)) {
            Some(s) if !s.is_empty() && !s.starts_with('#') => s,
            _ => fallback,
        }
    };
    let team_id = state.status_values.get(&1).copied().unwrap_or(0);
    // GoldSrc `CHudStatusBar::ParseStatusString` clears the target ID bar when
    // `StatusValue(1, 0)` (no player under crosshair) or `%pN` resolves to slot 0.
    if (trimmed.contains("%c") || trimmed.contains("%p")) && team_id <= 0 {
        return None;
    }
    let mut target_slot1: Option<u8> = None;
    let mut lines_out = Vec::new();
    for raw_line in trimmed.split(['\n', '\r']) {
        let mut line = raw_line.trim_start();
        // GoldSrc StatusText prefixes lines with `"1 "` / `"2 "` alignment/line indices.
        if let Some(first) = line.chars().next()
            && first.is_ascii_digit()
            && line.chars().nth(1).is_some_and(|c| c == ' ' || c == '\t')
        {
            line = line[2..].trim_start();
        }
        if line.is_empty() {
            continue;
        }
        let mut out = String::new();
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        let mut missing_target = false;
        while i < chars.len() {
            if chars[i] == '%' && i + 1 < chars.len() {
                let kind = chars[i + 1];
                if kind == '%' {
                    out.push('%');
                    i += 2;
                    continue;
                }
                let idx = chars
                    .get(i + 2)
                    .and_then(|c| c.to_digit(10))
                    .map(|d| d as u8);
                let val = idx.and_then(|n| state.status_values.get(&n).copied());
                match kind {
                    'p' => {
                        if let Some(slot1) = val.filter(|&v| v > 0) {
                            target_slot1 = u8::try_from(slot1).ok();
                            let slot0 = (slot1 - 1) as u8;
                            let name = names
                                .get(&slot0)
                                .cloned()
                                .unwrap_or_else(|| format!("Player #{slot1}"));
                            out.push_str(&name);
                        } else {
                            missing_target = true;
                        }
                        i += if idx.is_some() { 3 } else { 2 };
                        continue;
                    }
                    'c' => {
                        let lbl = match val.unwrap_or(team_id) {
                            1 => resolve_lbl("#Cstrike_Status_Friend", "Friend"),
                            2 => resolve_lbl("#Cstrike_Status_Enemy", "Enemy"),
                            3 => resolve_lbl("#Cstrike_Status_Hostage", "Hostage"),
                            _ => "",
                        };
                        out.push_str(lbl);
                        i += if idx.is_some() { 3 } else { 2 };
                        continue;
                    }
                    'i' => {
                        out.push_str(&val.unwrap_or(0).to_string());
                        i += if idx.is_some() { 3 } else { 2 };
                        continue;
                    }
                    'h' => {
                        out.push_str(resolve_lbl("#Cstrike_Status_Health", "Health"));
                        i += if idx.is_some() { 3 } else { 2 };
                        continue;
                    }
                    _ => {}
                }
            }
            out.push(chars[i]);
            i += 1;
        }
        if missing_target {
            return None;
        }
        let clean = out.trim();
        if !clean.is_empty() {
            lines_out.push(clean.to_string());
        }
    }
    let clean = lines_out.join("\n");
    if clean.is_empty() {
        return None;
    }
    // Color by target's actual team (`CT` blue, `TERRORIST` red, VIP yellow, Hostage green).
    let color_kind = if team_id == 3 {
        3
    } else if let Some(slot1) = target_slot1
        && let Some(player) = state.players.get(&slot1)
    {
        if (player.attrib & 4) != 0 {
            4
        } else if player.team.eq_ignore_ascii_case("CT") {
            1
        } else if player.team.eq_ignore_ascii_case("TERRORIST") {
            2
        } else {
            team_id.max(0) as u8
        }
    } else {
        team_id.max(0) as u8
    };
    Some((color_kind, clean))
}

/// `CHudHealth::CalcDamageDirection` (client.dll 0x1004f6a0): raises the pain arrows
/// `[front, right, back, left]` for one `Damage` message. Distance and direction are those from the
/// player's origin, with the pitch of the view; a hit within 50 units lights all four, and one
/// without a place puts them out.
pub fn damage_sides(hit: &DamageState, origin: Vec3, angles: Vec3, sides: &mut [f32; 4]) {
    if hit.health == 0 && hit.armor == 0 {
        return;
    }
    if hit.origin == Vec3::ZERO {
        *sides = [0.0; 4];
        return;
    }
    let delta = hit.origin - origin;
    if delta.length() <= 50.0 {
        *sides = [1.0; 4];
        return;
    }
    let dir = delta.normalize();
    let (forward, right, _) = angle_vectors(angles);
    let (front, side) = (dir.dot(forward), dir.dot(right));
    for (fade, dot) in sides.iter_mut().zip([front, side, -front, -side]) {
        if dot > 0.3 {
            *fade = fade.max(dot);
        }
    }
}

/// `giDmgFlags` (`client.dll` `0x101063a4`, 12 dwords): the damage mask that selects each slot of
/// the `CHudHealth` hazard-icon array. Slot `i` is drawn with sprite index
/// `m_HUD_dmg_bio + i`, where `m_HUD_dmg_bio = GetSpriteIndex("dmg_bio") + 1`
/// (`0x1004fc6b`; draw loop `0x1004e070`, message handler `0x1004f6a0`).
pub const DMG_ICON_FLAGS: [u32; 12] = [
    DMG_POISON,                  // 0x00020000
    DMG_ACID,                    // 0x00100000
    DMG_FREEZE | DMG_SLOWFREEZE, // 0x00400010
    DMG_DROWN,                   // 0x00004000
    DMG_BURN | DMG_SLOWBURN,     // 0x00200008
    DMG_NERVEGAS,                // 0x00010000
    DMG_RADIATION,               // 0x00040000
    DMG_SHOCK,                   // 0x00000100
    0x4000_0000,                 // DMG_CALTROP
    0x0080_0000,                 // DMG_TRANQ
    0x0000_0200,                 // DMG_CONCUSS
    0x8000_0000,                 // DMG_HALLUC
];

/// Hazard slots (indices into [`DMG_ICON_FLAGS`]) whose mask intersects `bits`, in slot order.
pub fn damage_hazard_slots(bits: u32) -> Vec<usize> {
    DMG_ICON_FLAGS
        .iter()
        .enumerate()
        .filter(|&(_, &f)| bits & f != 0)
        .map(|(i, _)| i)
        .collect()
}

/// Sprite name retail draws for hazard `slot`: the entry `slot` places after `dmg_bio` in the
/// `hud.txt` rows of the active resolution (`ordered_names`, file order, as `GetSpriteIndex`
/// sees them). `dmg_bio` itself is never drawn, and a slot that runs past the end of the list
/// (retail reads out of range there) draws nothing.
pub fn damage_icon_sprite_name(ordered_names: &[String], slot: usize) -> Option<&str> {
    let base = ordered_names.iter().position(|n| n == "dmg_bio")? + 1;
    ordered_names.get(base + slot).map(String::as_str)
}

/// Screen position of world `xy` on an overview image drawn into `rect`. `screen_aspect` is the
/// real screen width / height (retail `DrawOverviewLayer` places the image by the screen aspect,
/// not by the aspect of the rect it is shown in).
pub fn overview_marker_pos(
    rect: Rect,
    spec: &cs_assets::vgui_scripts::OverviewSpec,
    screen_aspect: f32,
    xy: [f32; 2],
) -> Pos2 {
    let uv = spec.world_to_overview_uv_aspect(xy, screen_aspect);
    Pos2::new(
        rect.left() + uv[0].clamp(0.02, 0.98) * rect.width(),
        rect.top() + uv[1].clamp(0.02, 0.98) * rect.height(),
    )
}

/// The flat overview with markers, without a map camera. Only the web shell still shows it.
#[allow(clippy::too_many_arguments)]
pub fn draw_overview_map(
    painter: &egui::Painter,
    rect: Rect,
    screen_aspect: f32,
    ov: &OverviewMapTex,
    hud: &HudState,
    local_eye: Vec3,
    local_yaw_deg: f32,
    draw_cones: bool,
    draw_names: bool,
    names: &BTreeMap<u8, String>,
) {
    painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(10, 14, 10, 210));
    painter.image(
        ov.texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );

    let to_screen =
        |xy: [f32; 2]| -> Pos2 { overview_marker_pos(rect, &ov.spec, screen_aspect, xy) };

    for (&slot, &pos) in &hud.radar {
        let p = to_screen([pos.x, pos.y]);
        painter.circle_filled(p, 4.0, Color32::from_rgb(130, 220, 255));
        if draw_names && let Some(name) = names.get(&slot.saturating_sub(1)) {
            crate::ui::vgui2::fallback_text::paint(
                painter,
                painter.ctx(),
                egui::Align2::LEFT_CENTER,
                p + Vec2::new(6.0, -4.0),
                name,
                11.0,
                Color32::WHITE,
            );
        }
    }
    for dot in hud.hostages.values() {
        let pos = dot.origin;
        let col = if dot.killed {
            Color32::from_rgb(255, 60, 60)
        } else {
            Color32::from_rgb(110, 175, 255)
        };
        painter.circle_filled(to_screen([pos.x, pos.y]), 4.0, col);
    }
    if let Some((pos, _)) = hud.bomb {
        painter.rect_filled(
            Rect::from_center_size(to_screen([pos.x, pos.y]), Vec2::splat(7.0)),
            0.0,
            Color32::from_rgb(255, 48, 32),
        );
    }

    let me = to_screen([local_eye.x, local_eye.y]);
    painter.circle_filled(me, 4.5, Color32::from_rgb(255, 210, 60));
    if draw_cones {
        let rad = local_yaw_deg.to_radians();
        let dir = Vec2::new(rad.cos(), -rad.sin()) * 26.0;
        painter.line_segment(
            [me, me + dir],
            Stroke::new(1.5, Color32::from_rgb(255, 220, 80)),
        );
    }
}

/// Format localized tutor/hint text from `HudText` / `HudTextArgs` using `titles.txt` + `LocalizationTable`.
pub fn format_hud_text_entry(
    raw: &str,
    args: &[String],
    titles: Option<&TitlesTable>,
    loc: Option<&LocalizationTable>,
) -> String {
    let base = titles
        .and_then(|t| t.get(raw))
        .map(|e| e.text.as_str())
        .unwrap_or(raw);
    crate::hudtext::format_screen_text(base, args, loc, titles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_122_overview_markers_use_the_screen_aspect_not_the_rect_aspect() {
        // de_dust2 origin must land at the image centre on a 4:3 screen even when the overview is
        // drawn into a differently shaped (shrunken) rect.
        let spec = cs_assets::vgui_scripts::OverviewSpec::parse(
            "global { ZOOM 1.50 ORIGIN -223 1097 -192 ROTATED 0 }",
        );
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
        let rect = screen.shrink2(Vec2::new(32.0, 72.0));
        let aspect = screen.width() / screen.height();
        let p = overview_marker_pos(rect, &spec, aspect, [-223.0, 1097.0]);
        assert!((p.x - rect.center().x).abs() < 0.5 && (p.y - rect.center().y).abs() < 0.5);
        // The wrong (rect) aspect would have moved it ~7% of the height off centre.
        let wrong =
            overview_marker_pos(rect, &spec, rect.width() / rect.height(), [-223.0, 1097.0]);
        assert!((wrong.y - rect.center().y).abs() > 10.0);
    }

    /// `client.dll` `0x10056240`, `0x10055750`: what is drawn, in which order and colour.
    #[test]
    fn the_map_is_drawn_in_the_order_of_its_list() {
        use crate::overview::{MapCamera, MapIcon};
        let ctx = egui::Context::default();
        let texture = |name: &str| {
            let image = egui::ColorImage::filled([8, 8], Color32::WHITE);
            ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
        };
        let sprites = MapSprites {
            icons: MapSprite::ALL
                .into_iter()
                .map(|s| (s, texture(s.path())))
                .collect(),
            tile: Some(texture("tile")),
            line: Some(texture("line")),
            cone: Some(texture("cone")),
        };
        let picture = texture("picture");
        let spec = OverviewSpec::parse(
            "global { ZOOM 1.50 ORIGIN -223 1097 -192 ROTATED 0 } layer { HEIGHT -192 }",
        );
        let icon = |sprite, z: f32, player| MapIcon {
            sprite,
            origin: Vec3::new(-223.0, 1097.0, z),
            angles: Vec3::ZERO,
            player,
        };
        let frame = MapFrame {
            cone: Some((Vec3::new(-223.0, 1097.0, 0.0), 0.0)),
            icons: vec![
                icon(MapSprite::Terrorist, 100.0, Some(2)),
                icon(MapSprite::Bomb, 0.0, None),
                // Higher than the first, which hides its own line and all but the top of this one.
                icon(MapSprite::CounterTerrorist, 150.0, Some(3)),
                // Below the map: hidden.
                icon(MapSprite::Hostage, -500.0, None),
            ],
            ..MapFrame::default()
        };
        let view = MapCamera::new(&spec).view(Vec3::new(20.0, 0.0, 0.0));
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(640.0, 480.0));
        let screen = MapScreen {
            rect,
            screen_aspect: 4.0 / 3.0,
            fov: 90.0,
            aspect_mode: "auto",
            widescreen_yfov: true,
        };
        let drawn = |layer: &str, picture: Option<&TextureHandle>| {
            let id = egui::LayerId::new(egui::Order::Middle, egui::Id::unique(layer));
            let painter = ctx.layer_painter(id);
            draw_map(&painter, view, &frame, &spec, picture, &sprites, &screen);
            ctx.graphics(|g| {
                g.get(id)
                    .unwrap()
                    .all_entries()
                    .map(|s| {
                        assert!(rect.contains_rect(s.clip_rect), "{:?}", s.clip_rect);
                        let egui::Shape::Mesh(mesh) = &s.shape else {
                            panic!("{:?}", s.shape);
                        };
                        // The picture is darker at the edges of its tiles.
                        let colors = mesh.vertices.iter().map(|v| v.color);
                        (mesh.texture_id, colors.max_by_key(|c| c.r()).unwrap())
                    })
                    .collect::<Vec<_>>()
            })
        };
        let icon_of = |s: MapSprite| (sprites.icons[&s].id(), Color32::WHITE);
        let mut want = vec![
            (picture.id(), Color32::WHITE),
            icon_of(MapSprite::Terrorist),
            icon_of(MapSprite::Bomb),
            icon_of(MapSprite::CounterTerrorist),
            // Orange, added to the picture: no alpha.
            (
                sprites.line.as_ref().unwrap().id(),
                Color32::from_rgba_premultiplied(77, 48, 0, 0),
            ),
            (
                sprites.cone.as_ref().unwrap().id(),
                Color32::from_rgba_premultiplied(255, 160, 0, 0),
            ),
        ];
        assert_eq!(drawn("with", Some(&picture)), want);
        want[0].0 = sprites.tile.as_ref().unwrap().id();
        assert_eq!(drawn("without", None), want);
    }

    #[test]
    fn gap_271_paused_plaque_sits_in_the_middle_24_pixels_above_the_centre() {
        let ctx = egui::Context::default();
        let image = egui::ColorImage::filled([64, 64], Color32::WHITE);
        let texture = ctx.load_texture("t", image, egui::TextureOptions::NEAREST);
        let plaque = PausedPlaque {
            texture,
            size: [64, 64],
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        // `Draw_Pic((vid.width - w) / 2, (vid.height - 48 - h) / 2)`.
        let r = plaque.rect(screen);
        assert_eq!((r.min.x, r.min.y), (608.0, 304.0));
        assert_eq!((r.width(), r.height()), (64.0, 64.0));
        // Not the middle of the screen: 24 above it.
        assert_eq!(r.center().y, screen.center().y - 24.0);
    }

    #[test]
    fn gap_271_the_installed_gfx_wad_has_the_64_by_64_paused_pic() {
        let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but the installed game was not found"
            );
            eprintln!("SKIPPED: the installed game was not found (set CS16_GAMEDIR)");
            return;
        };
        let ctx = egui::Context::default();
        let plaque = PausedPlaque::load(&ctx, &vfs).expect("gfx.wad has PAUSED");
        assert_eq!(plaque.size, [64, 64]);
    }

    /// `client.dll` `0x101063a4` table, byte-for-byte.
    #[test]
    fn gap_186_dmg_flags_table_matches_client_dll() {
        assert_eq!(
            DMG_ICON_FLAGS,
            [
                0x0002_0000,
                0x0010_0000,
                0x0040_0010,
                0x0000_4000,
                0x0020_0008,
                0x0001_0000,
                0x0004_0000,
                0x0000_0100,
                0x4000_0000,
                0x0080_0000,
                0x0000_0200,
                0x8000_0000,
            ]
        );
        assert_eq!(damage_hazard_slots(DMG_SLOWBURN), vec![4]);
        assert_eq!(damage_hazard_slots(DMG_SLOWFREEZE), vec![2]);
        assert_eq!(damage_hazard_slots(DMG_POISON | DMG_SHOCK), vec![0, 7]);
        assert!(damage_hazard_slots(DMG_CRUSH).is_empty());
    }

    fn names_at(text: &str, res: u32) -> Vec<String> {
        cs_assets::scheme::parse_hud_txt(text)
            .into_iter()
            .filter(|e| e.resolution == res)
            .map(|e| e.name)
            .collect()
    }

    /// Synthetic hud.txt in the retail row order (`dmg_poison` listed before `dmg_bio` at 640,
    /// after it at 320): the icon is `base = index(dmg_bio) + 1`, `base + slot`.
    #[test]
    fn gap_186_icon_is_the_sprite_slot_after_dmg_bio_in_hud_txt_order() {
        let txt = "9
dmg_bio 320 320hud4 0 0 32 32
dmg_poison 320 320hud4 0 0 32 32
dmg_chem 320 320hud4 32 0 32 32
dmg_cold 320 320hud4 64 0 32 32
dmg_poison 640 640hud8 128 0 64 64
dmg_bio 640 640hud8 128 0 64 64
dmg_chem 640 640hud8 0 0 64 64
dmg_drown 640 640hud8 64 0 64 64
";
        let n320 = names_at(txt, 320);
        assert_eq!(damage_icon_sprite_name(&n320, 0), Some("dmg_poison"));
        assert_eq!(damage_icon_sprite_name(&n320, 1), Some("dmg_chem"));
        assert_eq!(damage_icon_sprite_name(&n320, 2), Some("dmg_cold"));
        assert_eq!(
            damage_icon_sprite_name(&n320, 3),
            None,
            "past the list: nothing drawn"
        );
        let n640 = names_at(txt, 640);
        // Retail quirk: the 640 rows list dmg_poison *before* dmg_bio, so slot 0 is dmg_chem.
        assert_eq!(damage_icon_sprite_name(&n640, 0), Some("dmg_chem"));
        assert_eq!(damage_icon_sprite_name(&n640, 1), Some("dmg_drown"));
        // dmg_bio itself is never selected.
        for slot in 0..12 {
            assert_ne!(damage_icon_sprite_name(&n640, slot), Some("dmg_bio"));
            assert_ne!(damage_icon_sprite_name(&n320, slot), Some("dmg_bio"));
        }
        assert_eq!(damage_icon_sprite_name(&[], 0), None);
    }

    #[test]
    fn gap_186_retail_hud_txt_order_drives_hazard_icons() {
        let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but the installed game was not found"
            );
            eprintln!("SKIPPED: the installed game was not found (set CS16_GAMEDIR)");
            return;
        };
        let txt = vfs.read_string_lossy("sprites/hud.txt").expect("hud.txt");
        let n320 = names_at(&txt, 320);
        let n640 = names_at(&txt, 640);
        let at = |n: &[String]| -> Vec<Option<String>> {
            (0..8)
                .map(|s| damage_icon_sprite_name(n, s).map(str::to_string))
                .collect()
        };
        let some = |v: &[&str]| -> Vec<Option<String>> {
            v.iter().map(|s| Some((*s).to_string())).collect()
        };
        assert_eq!(
            at(&n320),
            some(&[
                "dmg_poison",
                "dmg_chem",
                "dmg_cold",
                "dmg_drown",
                "dmg_heat",
                "dmg_gas",
                "dmg_rad",
                "dmg_shock"
            ])
        );
        assert_eq!(
            &at(&n640)[..7],
            &some(&[
                "dmg_chem",
                "dmg_drown",
                "dmg_gas",
                "dmg_cold",
                "dmg_heat",
                "dmg_rad",
                "dmg_shock"
            ])[..]
        );
    }
}
