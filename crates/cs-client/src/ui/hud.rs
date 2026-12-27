//! 1-to-1 Counter-Strike 1.6 HUD rendered directly from real Valve `sprites/hud.txt`
//! (`640hud7.spr`, `640hud1.spr`, `640hud2.spr`, `640hud16.spr`, `radar640.spr`):
//! Health, Armor/Helmet, Buyzone/C4/Defuser left icons, Sprite-Digit Round Timer,
//! Sprite-Digit Money & Clip/Reserve Ammo, Translucent Radar, Weapon-Icon Killfeed,
//! Top Bucket Selector, AWP Sniper Scope, and C4 Plant/Defuse Bar.

use crate::ui::vgui2::fallback_text::{FontSpec, HintedText};
use std::collections::{BTreeMap, HashMap, HashSet};

use cs_assets::scheme::{HudSpriteEntry, load_hud_txt, load_tga_image, parse_hud_txt};
use cs_assets::spr::{GoldSrcSprite, SpriteTexFormat};
use cs_assets::vgui_font::SchemeFontSet;
use cs_assets::vgui_res::TextAlignment;
use cs_clientcore::HudState;
use cs_clientcore::hud::{BarState, DeathNotice, HudTextSource, ScreenFade, StatusIcon};
use cs_clientcore::screen_text::{ScreenText, TextPlace};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Stroke, TextureHandle, Vec2};
use glam::Vec3;

use crate::render::gamma::{GammaTables, display_gamma_key, display_gamma_tables};
use crate::render::lighting::{TextureKind, TextureUploadConfig, prepare_texture_mips};
use crate::ui::hud_color::{AMBER, HudColor};
use crate::ui::hud_extras::{
    OverviewMapTex, damage_hazard_slots, damage_sides, format_hud_text_entry, format_status_bar,
};
use crate::ui::hud_message::{self, message_start, shown_text};
use crate::ui::vgui2::{VguiRuntime, VguiTextDrawOpts};
use crate::ui::weapon_menu::WeaponMenu;
use crate::view::PlayerPose;

const TEAM_CT_COLOR: Color32 = Color32::from_rgb(153, 204, 255);
const TEAM_T_COLOR: Color32 = Color32::from_rgb(255, 64, 64);
const CHAT_SPEC_COLOR: Color32 = Color32::from_rgb(204, 204, 204);
/// The name in the crosshair when it is not a player's (client.dll `0x1010635c`: 1, 0.7, 0).
const STATUS_BAR_COLOR: Color32 = Color32::from_rgb(255, 178, 0);
const CHAT_GREEN_COLOR: Color32 = Color32::from_rgb(0, 204, 0);

use super::custom_radar::{self, RadarMap, RadarMotion, RadarSettings};
pub use super::say_text::HudChatEntry;
use super::say_text::{CHAT_LEFT, CHAT_LINES, SayTextSpan, chat_top, say_text_spans, wrap_spans};

/// Team color used for `CHudSayText` (`\x02` / `\x03`) spans: CT blue, T red, Spectator/other gray.
pub fn chat_team_color(team: Option<&str>) -> Color32 {
    match team {
        Some("CT") => TEAM_CT_COLOR,
        Some("TERRORIST") => TEAM_T_COLOR,
        _ => CHAT_SPEC_COLOR,
    }
}

pub use cs_clientcore::hud::PickupKind;

/// One card of the pickup history.
#[derive(Debug, Clone, PartialEq)]
pub struct PickupHistoryEntry {
    pub kind: PickupKind,
    pub end_time: f64,
}

/// Height of a weapon card, which sets the distance of the cards.
const PICKUP_CARD_HEIGHT: f32 = 45.0;

/// The pickup history: twelve places from the bottom up. A card keeps its place until its time is
/// over, and the first place is used again only when all are free or the screen is full.
#[derive(Debug, Clone, Default)]
pub struct PickupHistory {
    slots: [Option<PickupHistoryEntry>; 12],
    next: usize,
}

impl PickupHistory {
    pub fn slots(&self) -> &[Option<PickupHistoryEntry>] {
        &self.slots
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Adds what was picked up since the last frame (`client.dll:0x10046a70`, `0x10046b10`) and
    /// frees the places of old cards (`0x10046bc0`). The cards came at `stamp`; `life` is
    /// `hud_drawhistory_time`.
    pub fn update(
        &mut self,
        hud: &mut HudState,
        sprites: Option<&HudSprites>,
        screen_height: f32,
        stamp: f64,
        now: f64,
        life: f64,
    ) {
        for kind in hud.pickups.drain(..) {
            if matches!(kind, PickupKind::Ammo { amount: 0, .. }) {
                continue;
            }
            let used = self.next as f32 * (PICKUP_CARD_HEIGHT + 5.0);
            if self.next >= self.slots.len()
                || used + 2.0 * (PICKUP_CARD_HEIGHT + 36.0) > screen_height - 100.0
            {
                self.next = 0;
            }
            let slot = &mut self.slots[self.next];
            self.next += 1;
            // An item without a sprite, such as `item_kevlar`, takes a place and shows nothing.
            if let PickupKind::Item { classname } = &kind
                && sprites
                    .and_then(|sp| sp.sprite_size(classname, 1.0))
                    .is_none()
            {
                continue;
            }
            *slot = Some(PickupHistoryEntry {
                kind,
                end_time: stamp + life.trunc(),
            });
        }
        for i in 0..self.slots.len() {
            if self.slots[i].as_ref().is_some_and(|e| e.end_time <= now) {
                self.slots[i] = None;
                if self.slots.iter().all(Option::is_none) {
                    self.next = 0;
                }
            }
        }
    }
}

/// Map a CS 1.6 `WeaponId` (`1..=30`) to its `weapon_*` HUD script name.
pub fn weapon_name_from_id(weapon_id: u8) -> Option<&'static str> {
    match weapon_id {
        1 => Some("weapon_p228"),
        3 => Some("weapon_scout"),
        4 => Some("weapon_hegrenade"),
        5 => Some("weapon_xm1014"),
        6 => Some("weapon_c4"),
        7 => Some("weapon_mac10"),
        8 => Some("weapon_aug"),
        9 => Some("weapon_smokegrenade"),
        10 => Some("weapon_elite"),
        11 => Some("weapon_fiveseven"),
        12 => Some("weapon_ump45"),
        13 => Some("weapon_sg550"),
        14 => Some("weapon_galil"),
        15 => Some("weapon_famas"),
        16 => Some("weapon_usp"),
        17 => Some("weapon_glock18"),
        18 => Some("weapon_awp"),
        19 => Some("weapon_mp5navy"),
        20 => Some("weapon_m249"),
        21 => Some("weapon_m3"),
        22 => Some("weapon_m4a1"),
        23 => Some("weapon_tmp"),
        24 => Some("weapon_g3sg1"),
        25 => Some("weapon_flashbang"),
        26 => Some("weapon_deagle"),
        27 => Some("weapon_sg552"),
        28 => Some("weapon_ak47"),
        29 => Some("weapon_knife"),
        30 => Some("weapon_p90"),
        _ => None,
    }
}

/// `HasAmmo` (`client.dll:0x10044ea0`).
fn weapon_has_ammo(state: &HudState, w: &cs_clientcore::hud::WeaponInfo) -> bool {
    let spare = |kind: u8| state.ammo.get(&kind).is_some_and(|n| *n > 0);
    w.ammo1_max == 255
        || w.ammo1_type == 255
        || state.clips.get(&w.weapon_id).is_some_and(|n| *n > 0)
        || spare(w.ammo1_type)
        || spare(w.ammo2_type)
        || w.flags & 1 != 0
}

/// Compute stacked vertical Y coordinate for `CHudAmmo::DrawHistory` slot `slot` (`0..12`).
pub fn pickup_history_slot_y(screen_bottom: f32, max_h: f32, slot: usize, scale: f32) -> f32 {
    screen_bottom + (-36.0 * scale - max_h) * 2.0 - (max_h + 5.0 * scale) * (slot as f32)
}

/// Compute fade alpha (`0..=255`) for `CHudAmmo::DrawHistory`: `min(255, (end_time - now) * 80.0)`.
pub fn pickup_history_alpha(now: f64, end_time: f64) -> Option<u8> {
    let rem = end_time - now;
    if rem <= 0.0 {
        return None;
    }
    Some((rem * 80.0).clamp(0.0, 255.0) as u8)
}

pub use cs_clientcore::hud::{
    HIDEHUD_ALL, HIDEHUD_CROSSHAIR, HIDEHUD_FLASHLIGHT, HIDEHUD_HEALTH, HIDEHUD_MONEY,
    HIDEHUD_TIMER, HIDEHUD_WEAPONS,
};

/// GoldSrc `HideWeapon` visibility mask resolved from `state.hidden` (`HIDEHUD_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudVisibility {
    pub health_armor: bool,
    pub timer: bool,
    pub money: bool,
    pub ammo: bool,
    pub weapon_buckets: bool,
    /// The radar and the other things the health display draws without the suit.
    pub radar: bool,
    pub crosshair: bool,
}

///
/// client.dll `0x1004d9e0` (health, radar), `0x10046f20` (armour), `0x10043690` (money),
/// `0x10043a60` (ammo, bar, crosshair): a dead player who is no observer yet still has them.
pub fn compute_hud_visibility(
    suit: bool,
    observer_mode: i32,
    hidden: u8,
    timer_visible: bool,
) -> HudVisibility {
    if (hidden & HIDEHUD_ALL) != 0 {
        return HudVisibility {
            health_armor: false,
            timer: false,
            money: false,
            ammo: false,
            weapon_buckets: false,
            radar: false,
            crosshair: false,
        };
    }
    HudVisibility {
        health_armor: suit && observer_mode == 0 && (hidden & HIDEHUD_HEALTH) == 0,
        timer: timer_visible && (hidden & HIDEHUD_TIMER) == 0,
        money: observer_mode == 0 && (hidden & HIDEHUD_MONEY) == 0,
        ammo: suit && observer_mode != 4 && (hidden & HIDEHUD_WEAPONS) == 0,
        weapon_buckets: suit && observer_mode != 4 && (hidden & HIDEHUD_WEAPONS) == 0,
        radar: observer_mode == 0 && (hidden & HIDEHUD_HEALTH) == 0,
        crosshair: (hidden & HIDEHUD_CROSSHAIR) == 0
            && (observer_mode == 4 || (suit && (hidden & HIDEHUD_WEAPONS) == 0)),
    }
}

/// Whether the round timer may be drawn. Retail starts with it shown (`client.dll:0x10050ae9`),
/// `BombDrop` with the planted flag hides it (`0x10052fa9`) and `ShowTimer` shows it again
/// (`0x10053826`). The server sends `BombPickup` right before `ShowTimer` in `RestartRound`, so the
/// bomb state gives the same answer, also for a client that joins after `ShowTimer` went out.
pub fn round_timer_shown(bomb: Option<(Vec3, bool)>) -> bool {
    !matches!(bomb, Some((_, true)))
}

/// Horizontal places of the ammo group (`client.dll:0x10043a60`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmmoLayoutX {
    /// Clip number and the bar after it; `None` for weapons without a clip.
    pub clip: Option<(f32, f32)>,
    pub reserve_x: f32,
}

pub fn ammo_layout_x(screen_w: f32, digit_w: f32, icon_w: f32, has_clip: bool) -> AmmoLayoutX {
    if !has_clip {
        return AmmoLayoutX {
            clip: None,
            reserve_x: screen_w - 4.0 * digit_w - icon_w,
        };
    }
    let clip_x = screen_w - 8.0 * digit_w - icon_w;
    // Both numbers are three digits wide.
    let bar = clip_x + 3.0 * digit_w + (digit_w * 0.5).floor();
    AmmoLayoutX {
        clip: Some((clip_x, bar)),
        reserve_x: bar + (digit_w * 0.5).floor() + (digit_w * 0.1).floor(),
    }
}

/// Whole seconds the round timer shows: `(int)(end - now)`, not below 0 (`client.dll:0x1004dd80`).
pub fn round_timer_seconds(seconds_left: f64) -> i32 {
    (seconds_left as i32).max(0)
}

/// GoldSrc `CHudHealth::Draw` (`client.dll` `FUN_1004d9e0`) horizontal layout:
/// cross at `cross_w / 2`, digits at `cross_w + digit_w / 2`.
pub fn health_layout_x(cross_w: f32, digit_w: f32) -> (f32, f32) {
    (cross_w * 0.5, cross_w + digit_w * 0.5)
}

/// GoldSrc `CHudStatusIcons::Draw` (`client.dll` `FUN_10065570`) initial bottom anchor Y.
pub fn status_icon_anchor_y(screen_center_y: f32, scale: f32) -> f32 {
    screen_center_y - 5.0 * scale
}

/// GoldSrc `TextMsg` case 4 (`HUD_PRINTCENTER`, `client.dll` `FUN_10069560`) position and fixed RGB `(255, 180, 30)`.
pub fn center_print_layout(screen: Rect) -> (Pos2, Color32) {
    (
        Pos2::new(screen.center().x, screen.top() + screen.height() * 0.35),
        Color32::from_rgb(255, 180, 30),
    )
}

/// Retail `CHudRadar::Draw` (client.dll 0x1004e6c0) player dot size and RGBA (`FillRGBA` r,g,b,a):
/// teammates are violet-blue `150,75,250`, a visible bomb carrier or VIP is red `250,0,0`, both at
/// the base dot size; players marked with `trackplayer` have twice the size.
pub fn radar_player_dot_style(is_vip_or_bomb: bool, tracked: bool, dot_sz: i32) -> (i32, [u8; 4]) {
    if is_vip_or_bomb {
        (dot_sz, [250, 0, 0, 235])
    } else if tracked {
        (dot_sz * 2, [185, 20, 20, 235])
    } else {
        (dot_sz, [150, 75, 250, 235])
    }
}

/// Whether the radar paints this teammate red: the bomb carrier for Terrorist/unassigned viewers
/// (`g_iTeamNumber < 2`), the VIP for CT/unassigned viewers (`== 2 || == 0`), per `ScoreAttrib` bits.
pub fn radar_is_bomb_or_vip_blip(attrib: u8, local_team: Option<&str>) -> bool {
    let team_number = match local_team {
        Some(t) if t.eq_ignore_ascii_case("TERRORIST") => 1,
        Some(t) if t.eq_ignore_ascii_case("CT") => 2,
        Some(t) if t.eq_ignore_ascii_case("SPECTATOR") => 3,
        _ => 0,
    };
    (attrib & 2 != 0 && team_number < 2)
        || (attrib & 4 != 0 && (team_number == 2 || team_number == 0))
}

/// Filter active killfeed notices by `hud_deathnotice_time` (`client.dll` `FUN_10047d70`, `FUN_10048270`),
/// returning at most 4 newest entries in chronological order (empty when `max_age <= 0.0`).
pub fn filter_active_death_notices<'a>(
    feed: &'a [DeathNotice],
    times: Option<&[f64]>,
    now: f64,
    max_age: f32,
) -> Vec<&'a DeathNotice> {
    if !max_age.is_finite() || max_age <= 0.0 {
        return Vec::new();
    }
    let limit = f64::from(max_age);
    let mut kept: Vec<&'a DeathNotice> = feed
        .iter()
        .enumerate()
        .rev()
        .filter(
            |(idx, _)| match times.and_then(|ts| ts.get(*idx).copied()) {
                Some(t) => now >= t && (now - t) <= limit,
                None => true,
            },
        )
        .take(4)
        .map(|(_, entry)| entry)
        .collect();
    kept.reverse();
    kept
}

/// One HUD sprite texture. Retail puts the palette through `texgammatable` and the `gl_dither` step
/// at upload (`hw.dll:0x102408f0`), so the source pixels stay here for a change of the gamma.
struct HudSheet {
    tex: TextureHandle,
    size: [f32; 2],
    rgba: Vec<u8>,
    kind: TextureKind,
}

impl HudSheet {
    fn load(ctx: &egui::Context, name: String, spr: &GoldSrcSprite, frame: usize) -> Option<Self> {
        let f = spr.frames.get(frame)?;
        let kind = match spr.tex_format {
            SpriteTexFormat::IndexAlpha => TextureKind::IndexAlpha,
            SpriteTexFormat::AlphaTest => TextureKind::Masked,
            _ => TextureKind::Opaque,
        };
        let mut sheet = Self {
            tex: ctx.load_texture(
                name,
                egui::ColorImage::example(),
                egui::TextureOptions::LINEAR,
            ),
            size: [f.width as f32, f.height as f32],
            rgba: f.rgba.clone(),
            kind,
        };
        let img = sheet.image(&display_gamma_tables());
        sheet.tex.set(img, egui::TextureOptions::LINEAR);
        Some(sheet)
    }

    /// The texels for `src + dst` drawing: `[r, g, b, 255]` under a tint of alpha 0 makes the egui
    /// blend `(One, OneMinusSrcAlpha)` the additive one of `SPR_DrawAdditive`.
    fn image(&self, tables: &GammaTables) -> egui::ColorImage {
        let [w, h] = self.size;
        let mut level = self.texels(tables);
        let texels = self.rgba.as_chunks::<4>().0;
        for (px, src) in level.as_chunks_mut::<4>().0.iter_mut().zip(texels) {
            if self.kind == TextureKind::IndexAlpha {
                px[..3].fill(src[3]);
            }
            px[3] = 255;
        }
        egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &level)
    }

    /// The texels for alpha blending (`SPR_DrawHoles`).
    fn holes_image(&self, tables: &GammaTables) -> egui::ColorImage {
        let [w, h] = self.size;
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &self.texels(tables))
    }

    fn texels(&self, tables: &GammaTables) -> Vec<u8> {
        let [w, h] = self.size;
        let cfg = TextureUploadConfig {
            kind: self.kind,
            mipmaps: false,
        };
        prepare_texture_mips(w as u32, h as u32, &self.rgba, Some(tables), cfg)
            .swap_remove(0)
            .2
    }
}

/// Source rectangle of a HUD sprite in texels: `[x, y, width, height]`.
type SpriteRect = [f32; 4];

fn entry_rect(e: &HudSpriteEntry) -> SpriteRect {
    [e.x as f32, e.y as f32, e.width as f32, e.height as f32]
}

/// A HUD sprite quad as retail draws it (`hw.dll:0x1023b1c0`): the corners lie on pixel centres
/// (`pos + 0.5`) and the texture coordinates half a texel inside the rectangle, with linear
/// filtering. A mesh, because egui rounds the corners of an image shape to whole pixels.
fn paint_sprite_quad(
    painter: &egui::Painter,
    sheet: &HudSheet,
    [x, y, w, h]: SpriteRect,
    pos: Pos2,
    scale: f32,
    tint: Color32,
) {
    let [tw, th] = sheet.size;
    let uv = |start: f32, len: f32, p: f32| start + 0.5 + (p - 0.5) * (len - 1.0) / (len * scale);
    paint_half_covered_quad(
        painter,
        sheet.tex.id(),
        Rect::from_min_size(pos, Vec2::new(w, h) * scale),
        |p| Pos2::new(uv(x, w, p.x) / tw, uv(y, h, p.y) / th),
        // Alpha 0 so an additive sheet (texel alpha 255) never paints black quads.
        Color32::from_rgb_additive(tint.r(), tint.g(), tint.b()),
    );
}

/// A 2D quad as retail shows it: its corners lie on pixel centres and the four samples of a pixel
/// are averaged, so the first row and column and one more after the last are half covered.
/// `uv` maps an offset from `rect.min` to a texture coordinate.
fn paint_half_covered_quad(
    painter: &egui::Painter,
    tex: egui::TextureId,
    rect: Rect,
    uv: impl Fn(Pos2) -> Pos2,
    tint: Color32,
) {
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.reserve_vertices(9 * 4);
    mesh.reserve_triangles(9 * 2);
    let nodes = |len: f32| [0.0, 1.0, len, len + 1.0];
    let (xs, ys) = (nodes(rect.width()), nodes(rect.height()));
    for (j, rows) in ys.windows(2).enumerate() {
        for (i, cols) in xs.windows(2).enumerate() {
            let shift = u32::from(i != 1) + u32::from(j != 1);
            let part = |c: u8| ((u32::from(c) + ((1 << shift) >> 1)) >> shift) as u8;
            let (a, b) = (Pos2::new(cols[0], rows[0]), Pos2::new(cols[1], rows[1]));
            mesh.add_rect_with_uv(
                Rect::from_min_max(rect.min + a.to_vec2(), rect.min + b.to_vec2()),
                Rect::from_min_max(uv(a), uv(b)),
                Color32::from_rgba_premultiplied(
                    part(tint.r()),
                    part(tint.g()),
                    part(tint.b()),
                    part(tint.a()),
                ),
            );
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// `DrawHudNumber` flags (`client.dll:0x10053ad0`).
pub const DHN_DRAWZERO: u8 = 1;
pub const DHN_2DIGITS: u8 = 2;
pub const DHN_3DIGITS: u8 = 4;
pub const DHN_LEADING_ZERO: u8 = 8;

/// The digits `DrawHudNumber` (`client.dll:0x10053ad0`) draws as `(column, sprite index after
/// number_0)`, and the number of digit widths it advances. A value of 1000 and more has a first
/// "digit" of 10 and more, as in retail.
pub fn hud_number_cells(value: i32, flags: u8) -> (Vec<(i32, i32)>, i32) {
    let mut cells = Vec::new();
    let mut col = 0;
    if value <= 0 && flags & DHN_DRAWZERO == 0 {
        return (cells, 0);
    }
    let value = value.max(0);
    let blank = |cells: &mut Vec<(i32, i32)>, col: &mut i32| {
        if flags & DHN_LEADING_ZERO != 0 {
            cells.push((*col, 0));
        }
        *col += 1;
    };
    if value >= 100 {
        cells.push((col, value / 100));
        col += 1;
    } else if flags & DHN_3DIGITS != 0 {
        blank(&mut cells, &mut col);
    }
    if value >= 10 {
        cells.push((col, value % 100 / 10));
        col += 1;
    } else if flags & (DHN_2DIGITS | DHN_3DIGITS) != 0 {
        blank(&mut cells, &mut col);
    }
    cells.push((col, value % 10));
    (cells, col + 1)
}

/// Digits of the account number (`client.dll:0x100539f0`, `"%5i"`): `(column, digit)`; the sign of
/// a negative value is dropped together with one column.
pub fn account_number_cells(value: i32) -> Vec<(i32, i32)> {
    let text = format!("{value:5}");
    text.chars()
        .skip(usize::from(value < 0))
        .enumerate()
        .filter_map(|(col, c)| Some((col as i32, c.to_digit(10)? as i32)))
        .collect()
}

pub struct HudSprites {
    sheets: HashMap<String, HudSheet>,
    /// Bits of the gamma settings the sheets are uploaded with.
    gamma_key: std::sync::atomic::AtomicU64,
    entries: HashMap<String, HudSpriteEntry>,
    /// `hud.txt` sprite names in file order, per resolution (`CHud::VidInit` `0x100510a0` keeps
    /// only rows whose resolution is 640 when `ScreenWidth >= 640`, else 320; `GetSpriteIndex`
    /// indexes this list).
    sprite_order: HashMap<u32, Vec<String>>,
    /// Per-resolution height of `"number_0"` from `sprites/hud.txt` (`CHud::VidInit`
    /// `0x100512db..0x10051473`: `gHUD.m_iFontHeight = rc.bottom - rc.top`; `16` at 320, `25` at 640).
    font_heights: HashMap<u32, f32>,
    weapon_cards: HashMap<String, HudSpriteEntry>,
    weapon_cards_selected: HashMap<String, HudSpriteEntry>,
    /// `ammo` rectangle of the weapon scripts.
    weapon_ammo: HashMap<String, HudSpriteEntry>,
    pain_frames: Vec<HudSheet>,
    radar_tex: Option<HudSheet>,
    radar_opaque_tex: Option<TextureHandle>,
    /// Retail CS 1.6 `CHudSniperScope` quadrant corner arcs (`[nw, ne, sw, se]` from
    /// `sprites/scope_arc{_nw,_ne,_sw,}.tga`).
    scope_arcs: Option<[TextureHandle; 4]>,
    /// Legacy/weapon-script `zoom` sprite (`sprites/sniper_scope.spr` / `sprites/ch_sniper.spr`),
    /// loaded with GoldSrc `AlphaTest` palette-index 255 transparency.
    sniper_scope_spr: Option<HudSheet>,
    /// The `crosshair` of `sprites/observer.txt` and its place in the sheet.
    observer_crosshair: Option<(HudSheet, SpriteRect)>,
    /// `sprites/{320,640}_train.spr` (`CHudTrain`).
    train_sprites: Vec<crate::ui::cz_hud::TrainSprite>,
    /// `CSProgressBar.res` layout + scheme colours, when the VFS has the file.
    bot_progress_assets: Option<crate::ui::cz_hud::BotProgressAssets>,
}

/// Load `sniper_scope.spr` / `ch_sniper.spr` from VFS (preferring `weapon_awp.txt` `zoom` entry
/// when present) with GoldSrc `AlphaTest` palette index 255 transparency.
pub fn load_sniper_scope_sprite(vfs: &Vfs) -> Option<GoldSrcSprite> {
    if let Ok(text) = vfs.read_string_lossy("sprites/weapon_awp.txt") {
        let mut entries: Vec<HudSpriteEntry> = parse_hud_txt(&text)
            .into_iter()
            .filter(|e| e.name == "zoom")
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.resolution));
        for e in entries {
            let path = format!("sprites/{}.spr", e.sprite_name);
            if let Ok(spr) = GoldSrcSprite::load(vfs, &path) {
                return Some(spr);
            }
        }
    }
    GoldSrcSprite::load(vfs, "sprites/sniper_scope.spr")
        .or_else(|_| GoldSrcSprite::load(vfs, "sprites/ch_sniper.spr"))
        .ok()
}

/// The crosshair of the free look: the sprite and its place there (client.dll `0x10117cf4`).
fn load_observer_crosshair(vfs: &Vfs) -> Option<(GoldSrcSprite, SpriteRect)> {
    let list = vfs.read_string_lossy("sprites/observer.txt").ok()?;
    let entry = parse_hud_txt(&list)
        .into_iter()
        .filter(|e| e.name == "crosshair")
        .max_by_key(|e| e.resolution)?;
    let sprite = GoldSrcSprite::load(vfs, &format!("sprites/{}.spr", entry.sprite_name)).ok()?;
    Some((sprite, entry_rect(&entry)))
}

const WEAPON_CARD_FILES: &[&str] = &[
    "weapon_p228",
    "weapon_scout",
    "weapon_hegrenade",
    "weapon_xm1014",
    "weapon_c4",
    "weapon_mac10",
    "weapon_aug",
    "weapon_smokegrenade",
    "weapon_elite",
    "weapon_fiveseven",
    "weapon_ump45",
    "weapon_sg550",
    "weapon_galil",
    "weapon_famas",
    "weapon_usp",
    "weapon_glock18",
    "weapon_awp",
    "weapon_mp5navy",
    "weapon_m249",
    "weapon_m3",
    "weapon_m4a1",
    "weapon_tmp",
    "weapon_g3sg1",
    "weapon_flashbang",
    "weapon_deagle",
    "weapon_sg552",
    "weapon_ak47",
    "weapon_knife",
    "weapon_p90",
    "weapon_shield",
    "weapon_shieldgun",
];

impl HudSprites {
    pub fn load(ctx: &egui::Context, vfs: &Vfs) -> Self {
        let mut sheet_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut entries: HashMap<String, HudSpriteEntry> = HashMap::new();
        let mut sprite_order: HashMap<u32, Vec<String>> = HashMap::new();
        let mut font_heights: HashMap<u32, f32> = HashMap::new();
        if let Ok(list) = load_hud_txt(vfs) {
            for e in list {
                sprite_order
                    .entry(e.resolution)
                    .or_default()
                    .push(e.name.clone());
                if e.name == "number_0" && e.height > 0 {
                    font_heights.insert(e.resolution, e.height as f32);
                }
                if !e.sprite_name.is_empty() {
                    sheet_names.insert(e.sprite_name.clone());
                }
                let replace = match entries.get(&e.name) {
                    None => true,
                    Some(prev) => e.resolution >= prev.resolution,
                };
                if replace {
                    entries.insert(e.name.clone(), e);
                }
            }
        }

        let mut weapon_txt_stems: std::collections::BTreeSet<String> =
            WEAPON_CARD_FILES.iter().map(|s| (*s).to_string()).collect();
        for fname in vfs.list_dir("sprites", Some("txt")) {
            let lower = fname.to_ascii_lowercase();
            if lower.starts_with("weapon_")
                && let Some(stem) = fname
                    .strip_suffix(".txt")
                    .or_else(|| fname.strip_suffix(".TXT"))
            {
                weapon_txt_stems.insert(stem.to_string());
            }
        }

        let mut weapon_cards: HashMap<String, HudSpriteEntry> = HashMap::new();
        let mut weapon_cards_selected: HashMap<String, HudSpriteEntry> = HashMap::new();
        let mut weapon_ammo: HashMap<String, HudSpriteEntry> = HashMap::new();
        for wname in &weapon_txt_stems {
            let txt_path = format!("sprites/{wname}.txt");
            if let Ok(text) = vfs.read_string_lossy(&txt_path) {
                let mut picked: Option<HudSpriteEntry> = None;
                let mut picked_sel: Option<HudSpriteEntry> = None;
                let mut picked_ammo: Option<HudSpriteEntry> = None;
                for e in parse_hud_txt(&text) {
                    if !e.sprite_name.is_empty() {
                        sheet_names.insert(e.sprite_name.clone());
                    }
                    let slot = match e.name.as_str() {
                        "weapon" => &mut picked,
                        "weapon_s" => &mut picked_sel,
                        "ammo" => &mut picked_ammo,
                        _ => continue,
                    };
                    let replace = match slot {
                        None => true,
                        Some(prev) => {
                            (e.resolution == 640 && prev.resolution != 640)
                                || (prev.resolution != 640 && e.resolution > prev.resolution)
                        }
                    };
                    if replace {
                        *slot = Some(e);
                    }
                }
                let short = wname.strip_prefix("weapon_").unwrap_or(wname).to_string();
                if let Some(entry) = picked {
                    weapon_cards.insert(short.clone(), entry);
                }
                if let Some(entry) = picked_sel {
                    weapon_cards_selected.insert(short.clone(), entry);
                }
                if let Some(entry) = picked_ammo {
                    weapon_ammo.insert(short, entry);
                }
            }
        }

        let mut sheets = HashMap::new();
        for name in &sheet_names {
            let path = format!("sprites/{name}.spr");
            if let Ok(spr) = GoldSrcSprite::load(vfs, &path)
                && let Some(sheet) = HudSheet::load(ctx, format!("cs16_hud_{name}"), &spr, 0)
            {
                sheets.insert(name.clone(), sheet);
            }
        }

        let pain_frames = GoldSrcSprite::load(vfs, "sprites/640_pain.spr")
            .or_else(|_| GoldSrcSprite::load(vfs, "sprites/320_pain.spr"))
            .map(|spr| {
                (0..spr.frames.len())
                    .filter_map(|i| HudSheet::load(ctx, format!("cs16_hud_pain_{i}"), &spr, i))
                    .collect()
            })
            .unwrap_or_default();

        let radar_tex = GoldSrcSprite::load(vfs, "sprites/radar640.spr")
            .ok()
            .and_then(|spr| HudSheet::load(ctx, "cs16_hud_radar640".into(), &spr, 0));

        let radar_opaque_tex = GoldSrcSprite::load(vfs, "sprites/radaropaque640.spr")
            .or_else(|_| GoldSrcSprite::load(vfs, "sprites/radaropaque.spr"))
            .ok()
            .and_then(|spr| {
                let frame = spr.frames.first()?;
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width as usize, frame.height as usize],
                    &frame.rgba,
                );
                Some(ctx.load_texture(
                    "cs16_hud_radaropaque640",
                    img,
                    egui::TextureOptions::NEAREST,
                ))
            });

        // Retail `CHudSniperScope` loads `scope_arc_nw`, `scope_arc_ne`, `scope_arc_sw`, `scope_arc`.
        let load_arc = |name: &str, path: &str| -> Option<TextureHandle> {
            let mut img = load_tga_image(vfs, path).ok()?;
            // The captures show no partly covered pixel: any alpha above 0 is solid black.
            for px in img.rgba.as_chunks_mut::<4>().0 {
                px[3] = if px[3] > 0 { 255 } else { 0 };
            }
            let col = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.rgba,
            );
            Some(ctx.load_texture(name, col, egui::TextureOptions::NEAREST))
        };
        let scope_arcs = match (
            load_arc("cs16_hud_scope_arc_nw", "sprites/scope_arc_nw.tga"),
            load_arc("cs16_hud_scope_arc_ne", "sprites/scope_arc_ne.tga"),
            load_arc("cs16_hud_scope_arc_sw", "sprites/scope_arc_sw.tga"),
            load_arc("cs16_hud_scope_arc_se", "sprites/scope_arc.tga"),
        ) {
            (Some(nw), Some(ne), Some(sw), Some(se)) => Some([nw, ne, sw, se]),
            _ => None,
        };

        let load_holes = |name: &str, spr: &GoldSrcSprite| {
            HudSheet::load(ctx, name.into(), spr, 0).inspect(|sheet| {
                let img = sheet.holes_image(&display_gamma_tables());
                let mut tex = sheet.tex.clone();
                tex.set(img, egui::TextureOptions::LINEAR);
            })
        };
        let sniper_scope_spr = load_sniper_scope_sprite(vfs)
            .and_then(|spr| load_holes("cs16_hud_sniper_scope_spr", &spr));
        let observer_crosshair = load_observer_crosshair(vfs)
            .and_then(|(spr, rect)| Some((load_holes("cs16_hud_observer_crosshair", &spr)?, rect)));

        Self {
            sheets,
            entries,
            sprite_order,
            font_heights,
            weapon_cards,
            weapon_cards_selected,
            weapon_ammo,
            gamma_key: std::sync::atomic::AtomicU64::new(display_gamma_key()),
            pain_frames,
            radar_tex,
            radar_opaque_tex,
            scope_arcs,
            sniper_scope_spr,
            observer_crosshair,
            train_sprites: crate::ui::cz_hud::load_train_sprites(ctx, vfs),
            bot_progress_assets: crate::ui::cz_hud::load_bot_progress_assets(vfs),
        }
    }

    /// Uploads the sheets again when the gamma settings changed.
    fn sync_gamma(&self, ctx: &egui::Context) {
        let key = display_gamma_key();
        if self
            .gamma_key
            .swap(key, std::sync::atomic::Ordering::Relaxed)
            == key
        {
            return;
        }
        let tables = display_gamma_tables();
        let textures = ctx.tex_manager();
        let mut textures = textures.write();
        for sheet in self
            .sheets
            .values()
            .chain(&self.pain_frames)
            .chain(&self.radar_tex)
        {
            textures.set(
                sheet.tex.id(),
                egui::epaint::ImageDelta::full(sheet.image(&tables), egui::TextureOptions::LINEAR),
            );
        }
        let observer = self.observer_crosshair.as_ref().map(|(sheet, _)| sheet);
        for sheet in self.sniper_scope_spr.iter().chain(observer) {
            let image = sheet.holes_image(&tables);
            textures.set(
                sheet.tex.id(),
                egui::epaint::ImageDelta::full(image, egui::TextureOptions::LINEAR),
            );
        }
    }

    pub fn has_pain_sprites(&self) -> bool {
        self.pain_frames.len() >= 4
    }

    pub fn has_radar_textures(&self) -> (bool, bool) {
        (self.radar_tex.is_some(), self.radar_opaque_tex.is_some())
    }

    pub fn has_scope_arcs(&self) -> bool {
        self.scope_arcs.is_some()
    }

    pub fn has_sniper_scope_sprite(&self) -> bool {
        self.sniper_scope_spr.is_some()
    }

    pub fn has_sheet(&self, name: &str) -> bool {
        self.sheets.contains_key(name)
    }

    pub fn has_selected_weapon_card(&self, name: &str) -> bool {
        let short = name.strip_prefix("weapon_").unwrap_or(name);
        self.weapon_cards_selected
            .get(short)
            .is_some_and(|e| self.sheets.contains_key(&e.sprite_name))
    }

    pub fn weapon_card_size(&self, name: &str, scale: f32) -> Option<Vec2> {
        let short = name.strip_prefix("weapon_").unwrap_or(name);
        let e = self.weapon_cards.get(short)?;
        if !self.sheets.contains_key(&e.sprite_name) {
            return None;
        }
        Some(Vec2::new(e.width as f32 * scale, e.height as f32 * scale))
    }

    fn draw_entry_additive(
        &self,
        painter: &egui::Painter,
        e: &HudSpriteEntry,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) -> Option<Vec2> {
        let sheet = self.sheets.get(&e.sprite_name)?;
        paint_sprite_quad(painter, sheet, entry_rect(e), pos, scale, tint);
        Some(Vec2::new(e.width as f32, e.height as f32) * scale)
    }

    pub fn draw_weapon_card(
        &self,
        painter: &egui::Painter,
        name: &str,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) -> Option<Vec2> {
        let short = name.strip_prefix("weapon_").unwrap_or(name);
        let e = self.weapon_cards.get(short)?;
        self.draw_entry_additive(painter, e, pos, scale, tint)
    }

    fn draw_weapon_card_selected(
        &self,
        painter: &egui::Painter,
        name: &str,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) -> Option<Vec2> {
        let short = name.strip_prefix("weapon_").unwrap_or(name);
        let e = self
            .weapon_cards_selected
            .get(short)
            .or_else(|| self.weapon_cards.get(short))?;
        self.draw_entry_additive(painter, e, pos, scale, tint)
    }

    /// Sprite name retail `CHudHealth::DrawDamage` draws for hazard `slot` at `screen_width`
    /// (`hud_extras::damage_icon_sprite_name` over that resolution's `hud.txt` order).
    pub fn hazard_sprite_name(&self, slot: usize, screen_width: f32) -> Option<&str> {
        let res = if screen_width < 640.0 { 320 } else { 640 };
        crate::ui::hud_extras::damage_icon_sprite_name(self.sprite_order.get(&res)?, slot)
    }

    /// Hud sprite names of one `hud.txt` resolution in file order (test/diagnostic access).
    pub fn sprite_order_for(&self, resolution: u32) -> &[String] {
        self.sprite_order
            .get(&resolution)
            .map_or(&[], Vec::as_slice)
    }

    /// Retail `gHUD.m_iFontHeight` (`CHud::VidInit` `0x100512db..0x10051473`): height of
    /// `"number_0"` in the active `hud.txt` resolution bucket (`320` for `screen_width < 640`,
    /// `640` otherwise — `16.0` at 320 and `25.0` at 640 in retail `cstrike/sprites/hud.txt`).
    pub fn font_height_for_width(&self, screen_width: f32) -> Option<f32> {
        let res = if screen_width < 640.0 { 320 } else { 640 };
        self.font_heights
            .get(&res)
            .copied()
            .or_else(|| self.sprite_size("number_0", 1.0).map(|s| s.y))
    }

    pub fn sprite_size(&self, name: &str, scale: f32) -> Option<Vec2> {
        let e = self.entries.get(name)?;
        if !self.sheets.contains_key(&e.sprite_name) {
            return None;
        }
        Some(Vec2::new(e.width as f32 * scale, e.height as f32 * scale))
    }

    fn draw_sprite(
        &self,
        painter: &egui::Painter,
        name: &str,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) -> Option<Vec2> {
        let e = self.entries.get(name)?;
        self.draw_entry_additive(painter, e, pos, scale, tint)
    }

    /// Draws a sprite without its first `skip` rows (armour fill, `client.dll:0x10046f20`).
    fn draw_sprite_skip_rows(
        &self,
        painter: &egui::Painter,
        name: &str,
        pos: Pos2,
        scale: f32,
        tint: Color32,
        skip: f32,
    ) {
        if let Some(e) = self.entries.get(name)
            && let Some(sheet) = self.sheets.get(&e.sprite_name)
        {
            let [x, y, w, h] = entry_rect(e);
            if h > skip {
                let pos = pos + Vec2::new(0.0, skip * scale);
                paint_sprite_quad(painter, sheet, [x, y + skip, w, h - skip], pos, scale, tint);
            }
        }
    }

    /// Draws a sprite without its first `skip` columns (flashlight battery,
    /// `client.dll:0x1004a0a0`).
    fn draw_sprite_skip_columns(
        &self,
        painter: &egui::Painter,
        name: &str,
        pos: Pos2,
        scale: f32,
        tint: Color32,
        skip: f32,
    ) {
        if let Some(e) = self.entries.get(name)
            && let Some(sheet) = self.sheets.get(&e.sprite_name)
        {
            let [x, y, w, h] = entry_rect(e);
            if w > skip {
                let pos = pos + Vec2::new(skip * scale, 0.0);
                paint_sprite_quad(painter, sheet, [x + skip, y, w - skip, h], pos, scale, tint);
            }
        }
    }

    fn pain_frame_size(&self, frame_idx: usize, scale: f32) -> Option<Vec2> {
        let [w, h] = self.pain_frames.get(frame_idx)?.size;
        Some(Vec2::new(w, h) * scale)
    }

    fn draw_pain_frame(
        &self,
        painter: &egui::Painter,
        frame_idx: usize,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) {
        if let Some(sheet) = self.pain_frames.get(frame_idx) {
            let [w, h] = sheet.size;
            // `SPR_DrawAdditive` without a rectangle: the texture coordinates span 0..1.
            let mut mesh = egui::Mesh::with_texture(sheet.tex.id());
            mesh.add_rect_with_uv(
                Rect::from_min_size(pos + Vec2::splat(0.5), Vec2::new(w, h) * scale),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::from_rgb_additive(tint.r(), tint.g(), tint.b()),
            );
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    /// Sheet and rectangle of the `ammo` sprite of a weapon script.
    fn ammo_icon(&self, weapon_id: u8) -> Option<(&HudSheet, SpriteRect)> {
        if let Some(e) = weapon_name_from_id(weapon_id)
            .and_then(|n| self.weapon_ammo.get(n.strip_prefix("weapon_").unwrap_or(n)))
            && let Some(sheet) = self.sheets.get(&e.sprite_name)
        {
            return Some((sheet, entry_rect(e)));
        }
        let (sx, sy) = match weapon_id {
            1 => (120.0, 72.0),                             // p228
            3 | 24 | 28 => (72.0, 72.0),                    // scout / g3sg1 / ak47
            4 => (72.0, 96.0),                              // hegrenade
            5 | 21 | 29 => (0.0, 72.0),                     // xm1014 / m3 / knife
            6 => (96.0, 96.0),                              // c4
            7 | 12 | 16 => (96.0, 72.0),                    // mac10 / ump45 / usp
            8 | 13 | 14 | 15 | 20 | 22 | 27 => (0.0, 96.0), // aug / sg550 / galil / famas / m249 / m4a1 / sg552
            9 => (144.0, 96.0),                             // smokegrenade
            10 | 17 | 19 | 23 => (48.0, 72.0),              // elite / glock18 / mp5navy / tmp
            11 | 30 => (120.0, 96.0),                       // fiveseven / p90
            18 => (24.0, 96.0),                             // awp
            25 => (48.0, 96.0),                             // flashbang
            26 => (24.0, 72.0),                             // deagle
            _ => return None,
        };
        Some((self.sheets.get("640hud7")?, [sx, sy, 24.0, 24.0]))
    }

    pub(crate) fn draw_ammo_icon(
        &self,
        painter: &egui::Painter,
        weapon_id: u8,
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) -> Option<Vec2> {
        let (sheet, rect) = self.ammo_icon(weapon_id)?;
        paint_sprite_quad(painter, sheet, rect, pos, scale, tint);
        Some(Vec2::new(rect[2], rect[3]) * scale)
    }

    /// Width of `number_0`, the step between digits.
    fn digit_width(&self, scale: f32) -> f32 {
        self.sprite_size("number_0", scale)
            .map_or(20.0 * scale, |s| s.x)
    }

    fn draw_cells(
        &self,
        painter: &egui::Painter,
        cells: &[(i32, i32)],
        pos: Pos2,
        scale: f32,
        tint: Color32,
    ) {
        let step = self.digit_width(scale);
        for &(col, index) in cells {
            let pos = pos + Vec2::new(col as f32 * step, 0.0);
            if index < 10 {
                let _ = self.draw_sprite(painter, &format!("number_{index}"), pos, scale, tint);
            } else if let Some(name) = self.sprite_order.get(&640).and_then(|order| {
                let zero = order.iter().position(|n| n == "number_0")?;
                order.get(zero + index as usize)
            }) {
                let _ = self.draw_sprite(painter, name, pos, scale, tint);
            }
        }
    }

    /// `DrawHudNumber`; returns the x after the last digit.
    fn draw_hud_number(
        &self,
        painter: &egui::Painter,
        pos: Pos2,
        flags: u8,
        value: i32,
        scale: f32,
        tint: Color32,
    ) -> f32 {
        let (cells, width) = hud_number_cells(value, flags);
        self.draw_cells(painter, &cells, pos, scale, tint);
        pos.x + width as f32 * self.digit_width(scale)
    }
}

/// A row of the numbers of the HUD in the middle of `at`: health, armor, the clock and the money,
/// two in each colour.
pub(crate) fn paint_sample(
    painter: &egui::Painter,
    sprites: Option<&HudSprites>,
    at: Rect,
    scale: f32,
    colors: [Color32; 2],
) {
    let step = at.width() / 4.0;
    for (i, (icon, value, flags)) in [
        ("cross", 100, DHN_DRAWZERO | DHN_3DIGITS),
        ("suit_full", 100, DHN_DRAWZERO | DHN_3DIGITS),
        ("stopwatch", 45, DHN_DRAWZERO | DHN_2DIGITS),
        ("dollar", 800, DHN_DRAWZERO | DHN_3DIGITS),
    ]
    .into_iter()
    .enumerate()
    {
        let color = colors[i / 2];
        let left = at.left() + step * i as f32 + 16.0 * scale;
        let Some((sprites, size)) =
            sprites.and_then(|sprites| Some((sprites, sprites.sprite_size(icon, scale)?)))
        else {
            let middle = Pos2::new(left, at.center().y);
            let font = FontSpec::monospace(18.0 * scale);
            painter.hinted_text(
                middle,
                egui::Align2::LEFT_CENTER,
                value.to_string(),
                font,
                color,
            );
            continue;
        };
        let tint = hud_additive_color(color, 100);
        let top = |tall: f32| (at.center().y - tall / 2.0).round();
        let _ = sprites.draw_sprite(painter, icon, Pos2::new(left, top(size.y)), scale, tint);
        let x = left + size.x + 4.0 * scale;
        let digits = Pos2::new(
            x,
            top(sprites.sprite_size("number_0", scale).map_or(0.0, |s| s.y)),
        );
        sprites.draw_hud_number(painter, digits, flags, value, scale, tint);
    }
}

/// What the HUD draws one frame: the state the server's messages built, the shell's own timed
/// logs, and the local player's place for the radar.
pub struct HudView<'a> {
    pub hud: &'a HudState,
    /// The session clock (what `RoundTime` and the bars count against).
    pub now: f64,
    pub time_sec: f32,
    pub names: &'a BTreeMap<u8, String>,
    /// The weapons the player carries (`weapon_id`s).
    pub owned: &'a HashSet<u8>,
    pub feed: &'a [DeathNotice],
    pub chat: &'a [String],
    pub center: Option<&'a str>,
    pub weapon_switch_timer: f32,
    pub alive: bool,
    /// The suit bit of the client data ([`cs_clientcore::HudClientData`]).
    pub suit: bool,
    /// A sniper scope is up (the fov is narrow).
    pub scoped: bool,
    /// The player's origin (`gHUD.m_vecOrigin`, not the eye): the radar measures from it.
    pub origin: Vec3,
    pub yaw_deg: f32,
}

/// The seconds a `ScreenFade` message is shown for, and its colour alpha now (`0..=255`).
/// `duration` and `holdTime` use `FIXED 4.12` (`1/4096 s`) and `FFADE_IN`/`FFADE_OUT`/
/// `FFADE_MODULATE`/`FFADE_STAYOUT` follow `ReGameDLL_CS regamedll/engine/shake.h:44-57`;
/// `fadeTotalEnd` semantics match Xash3D FWGS `screenfade.h:23`.
pub fn screen_fade_alpha(fade: &ScreenFade, now: f64) -> f32 {
    let dur = f64::from(fade.duration) / 4096.0;
    let hold = f64::from(fade.hold_time) / 4096.0;
    let t = (now - fade.started_at).max(0.0);
    let a = f64::from(fade.color[3]);
    let fade_out = fade.flags & 1 != 0;
    let stay = fade.flags & 4 != 0;
    let v = if fade_out {
        let k = if dur > 0.0 {
            (t / dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if stay || t < dur + hold { a * k } else { 0.0 }
    } else if t < hold {
        a
    } else if dur > 0.0 {
        a * (1.0 - ((t - hold) / dur).clamp(0.0, 1.0))
    } else {
        0.0
    };
    v as f32
}

/// `amber` is for an icon that came without a colour.
fn status_color(icon: &StatusIcon, flash_on: bool, amber: Color32) -> Option<Color32> {
    if icon.status == 0 {
        return None;
    }
    if icon.status == 2 && !flash_on {
        return Some(Color32::from_rgb(250, 0, 0));
    }
    Some(match icon.color {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => amber,
    })
}

/// Persistent HUD animation/fade/blink timers (`CHudHealth`, `CHudBattery`, `CHudAmmo`,
/// `CHudAccountBalance`, `CHudRoundTimer`, `CHudStatusIcons`, `CHudScenarioStatus`, `CHudRadar`).
#[derive(Debug, Clone, Default)]
pub struct HudAnimState {
    /// The time of the last picture and what passed since the one before (`gHUD.m_flTime`,
    /// `m_flTimeDelta`).
    pub time: f32,
    pub time_delta: f32,
    /// How many steps the effects that count pictures take in the next one: one as in the
    /// original (`None`), or as many as at 100 pictures a second.
    pub steps: Option<u32>,
    pub last_health: Option<u8>,
    pub health_fade: f32,
    pub last_armor: Option<i16>,
    pub armor_fade: f32,
    pub last_weapon_seq: u32,
    pub ammo_fade: f32,
    pub last_hud_resets: u32,
    pub last_money_seq: u32,
    pub money_fade: f32,
    pub money_delta_fade: f32,
    pub last_blink_seq: u32,
    pub money_blink_amt: i32,
    pub money_blink_next: f32,
    pub timer_panic_color: bool,
    pub timer_panic_next: f32,
    /// `HudState::round_time_at` of the last frame.
    pub last_round_time_at: f64,
    pub status_flash_red: bool,
    pub status_flash_next: f32,
    pub last_scenario_seq: u32,
    pub scenario_active: bool,
    pub scenario_alpha: i32,
    pub scenario_flash_alpha: i32,
    pub scenario_flash_interval: f32,
    pub scenario_next_flash: f32,
    pub last_damage_seq: u32,
    pub pain_fades: [f32; 4],
    /// Active hazard icon slots (`giDmgFlags` index) -> expiry time (`CHudHealth::m_dmg[i].fExpireTime`).
    pub hazard_expires: BTreeMap<usize, f64>,
    /// The active hazard slots in the order they appeared.
    pub hazard_order: Vec<usize>,
    /// The `HudState::bar` of the last picture, and when it starts and ends.
    pub last_bar: Option<BarState>,
    pub bar: Option<(f32, f32)>,
    /// Stepped on its own, while the custom radar is on.
    pub radar: RadarMotion,
}

/// Height of the bar of planting and defusing.
const BAR_TALL: f32 = 10.0;

/// When a bar first drawn at `now` starts and ends (client.dll `0x1004dc20`, `0x1004fe50`).
fn bar_times(bar: &BarState, now: f32) -> (f32, f32) {
    let duration = f32::from(bar.duration);
    let done = duration * 0.01 * f32::from(bar.start_percent);
    (now - done, duration + now - done)
}

/// Upper left corner and width of the bar: half the picture, in whole pixels (client.dll
/// `0x1004fb90`).
fn bar_place(screen: Rect) -> (Pos2, f32) {
    let wide = (screen.width() * 0.5).trunc();
    let corner = Vec2::new((wide / 2.0).trunc(), (screen.height() * 0.5 + 64.0).trunc());
    (screen.min + corner, wide)
}

/// The filled pixels of the bar at `now`; `None` when it is not drawn.
fn bar_filled((start, end): (f32, f32), now: f32, screen_wide: f32) -> Option<f32> {
    let full = (screen_wide * 0.5).trunc() - 4.0;
    (start <= now && now <= end).then(|| ((now - start) * full / (end - start)).trunc().min(full))
}

impl HudAnimState {
    /// The state for another game. The time of the last picture stays (`gHUD.m_flTime`).
    pub fn restart(&mut self) {
        *self = Self {
            time: self.time,
            ..Self::default()
        };
    }

    pub fn step(&mut self, hud: &HudState, now: f64) {
        self.step_with_pose(hud, now, Vec3::ZERO, Vec3::ZERO);
    }

    /// What the elements do after they are drawn: ammo (client.dll `0x10043a60`), scenario icon
    /// (`0x10064cc0`), hazard icons (`0x1004e070`) and pain arrows (`0x1004e290`).
    fn after_the_last_picture(&mut self) {
        let (dt, now) = (self.time_delta, self.time);
        self.ammo_fade = (self.ammo_fade - dt * 20.0).max(0.0);
        for _ in 0..self.steps.unwrap_or(1) {
            if self.scenario_alpha > 100 {
                self.scenario_alpha = (self.scenario_alpha as f32 * 0.9) as i32;
            }
        }
        if self.scenario_flash_interval != 0.0 && now >= self.scenario_next_flash {
            self.scenario_alpha = self.scenario_flash_alpha;
            self.scenario_next_flash = self.scenario_flash_interval + now;
        }
        for p in &mut self.pain_fades {
            *p = if *p <= 0.4 {
                0.0
            } else {
                (*p - dt * 2.0).max(0.0)
            };
        }
        let pulse = ((now * 2.0).sin().abs() * 256.0) as i32;
        self.hazard_expires
            .retain(|_, exp| *exp > f64::from(now) || pulse >= 40);
        self.hazard_order
            .retain(|slot| self.hazard_expires.contains_key(slot));
    }

    /// The state for the picture at `now`: once per picture. The fades follow the time of the game
    /// between two pictures (`CHud::Redraw`, client.dll `0x10053e80`), so they stop with it, and
    /// the first picture ends all of them. `origin` and `angles` are the player's own: no eye
    /// height and no recoil.
    pub fn step_with_pose(&mut self, hud: &HudState, now: f64, origin: Vec3, angles: Vec3) {
        self.after_the_last_picture();
        let last_picture = self.time;
        self.time_delta = (now as f32 - self.time).max(0.0);
        self.time = now as f32;

        if self.last_health != Some(hud.health) {
            if self.last_health.is_some() {
                self.health_fade = 100.0;
            }
            self.last_health = Some(hud.health);
        }
        if self.last_armor != Some(hud.armor) {
            if self.last_armor.is_some() {
                self.armor_fade = 100.0;
            }
            self.last_armor = Some(hud.armor);
        }
        // Every active `CurWeapon` restarts the fade (client.dll 0x100462a0), `AmmoX` does not.
        if self.last_weapon_seq != hud.current_weapon_seq {
            self.last_weapon_seq = hud.current_weapon_seq;
            self.ammo_fade = 200.0;
        }
        // `ResetHUD` sets the shown money to 0, so the money of a new life fades in as a gain
        // (client.dll 0x100456b0, 0x10046530).
        if self.last_hud_resets != hud.hud_resets {
            self.last_hud_resets = hud.hud_resets;
            self.money_fade = 0.0;
            self.money_delta_fade = 0.0;
            self.money_blink_amt = 0;
            self.timer_panic_color = false;
            self.timer_panic_next = 0.0;
            // client.dll 0x10064e20.
            self.scenario_active = false;
            self.scenario_next_flash = 0.0;
            // client.dll `0x100659b0`: the first icon of a life starts in red.
            self.status_flash_red = false;
            self.status_flash_next = 0.0;
        }
        if self.last_money_seq != hud.money_change_seq {
            self.last_money_seq = hud.money_change_seq;
            if hud.money_change != 0 {
                self.money_fade = 5.0;
                self.money_delta_fade = 2.5;
            }
        }
        let dt = self.time_delta;
        self.health_fade = (self.health_fade - dt * 20.0).max(0.0);
        self.armor_fade = (self.armor_fade - dt * 20.0).max(0.0);
        self.money_fade = (self.money_fade - dt).max(0.0);
        self.money_delta_fade = (self.money_delta_fade - dt).max(0.0);

        // The bar counts from the first picture after its message.
        if self.last_bar != hud.bar {
            self.last_bar = hud.bar;
            self.bar = hud.bar.map(|bar| bar_times(&bar, now as f32));
        }

        if hud.blink_account_seq != self.last_blink_seq {
            self.last_blink_seq = hud.blink_account_seq;
            self.money_blink_amt = i32::from(hud.blink_account) * 2;
            self.money_blink_next = 0.0;
        }
        // These clocks are `float`s with a `double` added: at some frame rates the rounding decides
        // which picture changes.
        let later = |secs: f64| (f64::from(now as f32) + secs) as f32;
        if self.money_blink_amt > 0 && now as f32 > self.money_blink_next {
            self.money_blink_amt -= 1;
            self.money_blink_next = later(0.1);
        }

        // `ResetHUD` (above) and every `RoundTime` make the clock amber again (client.dll
        // 0x1004fc10, 0x10050060); above 30 seconds the colour stays as it is (0x1004dd80).
        if self.last_round_time_at != hud.round_time_at {
            self.last_round_time_at = hud.round_time_at;
            self.timer_panic_color = false;
            self.timer_panic_next = 0.0;
        }
        let secs = hud.round_seconds_left(now) as i32;
        if secs < 1 {
            self.timer_panic_color = true;
        } else if secs < 31 {
            let iv = if secs < 3 {
                0.05
            } else if secs < 6 {
                0.1
            } else if secs < 11 {
                0.2
            } else if secs < 21 {
                0.4
            } else {
                0.8
            };
            if now as f32 > self.timer_panic_next {
                self.timer_panic_color = !self.timer_panic_color;
                self.timer_panic_next = later(iv);
            }
        }

        if hud.status_icons.started() && now as f32 > self.status_flash_next {
            self.status_flash_red = !self.status_flash_red;
            self.status_flash_next = later(0.1);
        }

        // `MsgFunc_Scenario` (client.dll 0x10064e60). The icon that goes leaves its flashing behind.
        if hud.scenario_seq != self.last_scenario_seq {
            self.last_scenario_seq = hud.scenario_seq;
            let was_active = self.scenario_active;
            self.scenario_active = false;
            if let Some(sc) = hud.scenario.as_ref().filter(|sc| sc.alpha > 0) {
                self.scenario_active = true;
                self.scenario_flash_alpha = i32::from(sc.alpha).max(100);
                if !was_active {
                    self.scenario_alpha = i32::from(sc.alpha);
                }
                if let Some((rate, delay)) = sc.flash
                    && self.scenario_alpha != 100
                {
                    self.scenario_flash_interval = f32::from(rate) * 0.01;
                    if self.scenario_next_flash == 0.0 {
                        self.scenario_next_flash = last_picture;
                    }
                    self.scenario_next_flash += f32::from(delay) * 0.01;
                }
            }
        }

        if hud.damage_seq != self.last_damage_seq {
            self.last_damage_seq = hud.damage_seq;
            if let Some(d) = hud.damage {
                damage_sides(&d, origin, angles, &mut self.pain_fades);
                let came = hud.damage_history.back().map_or(now, |(_, at)| *at);
                for haz in damage_hazard_slots(d.bits) {
                    if self.hazard_expires.insert(haz, came + 2.0).is_none() {
                        self.hazard_order.push(haz);
                    }
                }
            }
        }
    }
}

/// Seconds between two changes of a blinking radar dot.
pub(super) const RADAR_BLINK_SECS: f64 = 0.15;
/// The same for the planted bomb and dead hostages, a `float` in the original.
pub(super) const RADAR_FAST_BLINK_SECS: f64 = 0.15_f32 as f64;
/// The same for the dropped bomb and hostages.
const RADAR_SLOW_BLINK_SECS: f64 = 0.35_f32 as f64;

/// GoldSrc `MIN_ALPHA = 100` fade curve used by `CHudHealth` and `CHudBattery`.
pub fn hud_fade_alpha(fade: f32) -> u8 {
    if fade > 0.0 {
        ((fade / 100.0) * 128.0 + 100.0).clamp(100.0, 255.0) as u8
    } else {
        100
    }
}

/// `CHudAmmo::Draw` (`FUN_10043a60`) fade curve: `max(100, fade)` decaying from 200 -> 100 over 5 s.
pub fn ammo_fade_alpha(fade: f32) -> u8 {
    fade.clamp(100.0, 255.0) as u8
}

/// GoldSrc `ScaleColors` (`client.dll` `FUN_10054540`).
pub fn scale_colors(rgb: Color32, alpha: u8) -> [u8; 3] {
    let a = f32::from(alpha) / 255.0;
    [
        (f32::from(rgb.r()) * a) as u8,
        (f32::from(rgb.g()) * a) as u8,
        (f32::from(rgb.b()) * a) as u8,
    ]
}

/// Scale `rgb` by GoldSrc `alpha` (`0..=255`) and pack as an `egui` additive color (`a = 0`).
pub fn hud_additive_color(rgb: Color32, alpha: u8) -> Color32 {
    let [r, g, b] = scale_colors(rgb, alpha);
    Color32::from_rgb_additive(r, g, b)
}

/// What `FillRGBA` adds to the picture: the graphics card rounds the product, while client.dll
/// cuts it off in the colours of sprites and texts ([`scale_colors`]).
pub fn fill_additive_color(rgb: Color32, alpha: u8) -> Color32 {
    let c = |v: u8| ((u32::from(v) * u32::from(alpha) + 127) / 255) as u8;
    Color32::from_rgb_additive(c(rgb.r()), c(rgb.g()), c(rgb.b()))
}

pub struct HudExtrasContext<'a> {
    pub titles: Option<&'a cs_assets::vgui_scripts::TitlesTable>,
    pub loc: Option<&'a cs_assets::scheme::LocalizationTable>,
    pub overview: Option<&'a OverviewMapTex>,
    pub buckets: Option<&'a WeaponMenu>,
    pub anim: Option<&'a HudAnimState>,
    pub chat_entries: Option<&'a [HudChatEntry]>,
    pub death_times: Option<&'a [f64]>,
    /// The chat stands above the bottom bar of a spectator.
    pub chat_over_bar: bool,
    pub chat_input_open: bool,
    pub pickup_history: &'a [Option<PickupHistoryEntry>],
    pub hud_draw: bool,
    /// 0 puts the name in the crosshair above the health, others this many lines under the middle.
    pub hud_centerid: f32,
    pub hud_saytext_internal: bool,
    pub hud_deathnotice_time: f32,
    /// The round time is not drawn under the scoreboard. The death notices are (client.dll
    /// `0x10047d70` leaves them out for a command menu alone).
    pub scoreboard_open: bool,
    /// A window of the game is open: MOTD, team, class or buy menu (the viewport's current menu,
    /// client.dll 0x100b32e0).
    pub window_open: bool,
    pub cl_radartype: bool,
    pub observer_mode: i32,
    /// The bars of a spectator are up: they hide the clock.
    pub spectator_bars: bool,
    pub con_color: [u8; 3],
    /// `cl_hud_color`, in the place of the amber of the original.
    pub hud_color: HudColor,
    pub scr_centertime: f32,
    /// Local player team (`"CT"` / `"TERRORIST"`) used to filter radar allies and hide bomb from CTs.
    pub local_team: Option<&'a str>,
    /// The number of the local player (1-based), who has no dot on the radar.
    pub local_number: u8,
    /// Players marked with `trackplayer`, bit `n - 1` for number `n`.
    pub tracked_players: u32,
    /// `drawradar` / `hideradar`: the `CHudRadar` enable byte (client.dll `this+128`).
    pub radar_visible: bool,
    /// The custom radar takes the place of the original one.
    pub custom_radar: Option<RadarSettings>,
    /// The player a spectator looks through, for the custom radar: in the original there is no
    /// radar for spectators.
    pub watched: Option<PlayerPose>,
    /// What the custom radar knows of the map.
    pub radar_map: Option<&'a RadarMap>,
    /// `cl_crosshair_sniper_width` with `cl_crosshair_custom`, 1 is the original.
    pub scope_line: f32,
    /// `cl_observercrosshair` with `crosshair`.
    pub observer_crosshair: bool,
    /// Night-vision overlay alpha (`CHudNightVision` `this+24`: 110, `+/-nvgadjust` 30..=220).
    pub nvg_alpha: u8,
}

impl Default for HudExtrasContext<'_> {
    fn default() -> Self {
        Self {
            titles: None,
            loc: None,
            overview: None,
            buckets: None,
            anim: None,
            chat_entries: None,
            death_times: None,
            chat_over_bar: false,
            chat_input_open: false,
            pickup_history: &[],
            hud_draw: true,
            hud_centerid: 0.0,
            hud_saytext_internal: true,
            hud_deathnotice_time: 6.0,
            scoreboard_open: false,
            window_open: false,
            cl_radartype: false,
            observer_mode: 0,
            spectator_bars: false,
            con_color: [255, 180, 30],
            hud_color: HudColor::Original,
            scr_centertime: 2.0,
            local_team: None,
            local_number: 0,
            tracked_players: 0,
            radar_visible: true,
            custom_radar: None,
            watched: None,
            radar_map: None,
            scope_line: 1.0,
            observer_crosshair: true,
            nvg_alpha: 110,
        }
    }
}

impl HudExtrasContext<'_> {
    /// Populate CVar-controlled HUD toggles (`hud_draw`, `hud_centerid`, `con_color`, etc.)
    /// from `CVarRegistry`. Shared across native `cs-client` and WASM `cs-web`.
    pub fn apply_cvars(&mut self, cvars: &cs_cvar::CVarRegistry) {
        self.hud_draw = cvars.get_bool("hud_draw");
        self.hud_centerid = cvars.get_f32("hud_centerid");
        self.hud_saytext_internal = cvars.get_bool("hud_saytext_internal");
        let dnt = cvars.get_f32("hud_deathnotice_time");
        if dnt.is_finite() {
            self.hud_deathnotice_time = dnt;
        }
        self.cl_radartype = cvars.get_bool("cl_radartype");
        self.hud_color = HudColor::from_cvars(cvars);
        self.radar_visible = cvars.radar_visible();
        self.custom_radar = RadarSettings::from_cvars(cvars);
        self.scope_line = if cvars.get_bool("cl_crosshair_custom") {
            let width = cvars.get_f32("cl_crosshair_sniper_width");
            width.round().clamp(0.0, 20.0)
        } else {
            1.0
        };
        self.observer_crosshair =
            cvars.get_bool("cl_observercrosshair") && cvars.get_bool("crosshair");
        self.tracked_players = cvars.tracked_players();
        self.nvg_alpha = cvars.nvg_adjust().clamp(0, 255) as u8;
        let ct = cvars.get_f32("scr_centertime");
        if ct.is_finite() && ct > 0.0 {
            self.scr_centertime = ct;
        }
        if let Some(c) = parse_con_color(cvars.get_str("con_color")) {
            self.con_color = c;
        }
    }
}

/// `con_color` cvar (`"R G B"`, 0..255 each) as used by the engine for console/notify text;
/// `None` for anything that is not three bytes.
pub fn parse_con_color(s: &str) -> Option<[u8; 3]> {
    let mut nums = s.split_whitespace().filter_map(|p| p.parse::<u8>().ok());
    match (nums.next(), nums.next(), nums.next()) {
        (Some(r), Some(g), Some(b)) => Some([r, g, b]),
        _ => None,
    }
}

/// The most the list of the weapons takes: five columns, one of them with cards.
const WEAPON_LIST: Vec2 = Vec2::new(272.0, 240.0);

fn weapon_list_left(screen: Rect) -> f32 {
    screen.left() + if screen.width() >= 640.0 { 138.0 } else { 70.0 }
}

pub(super) struct HudFontCtx<'a> {
    runtime: &'a mut VguiRuntime,
    vfs: Option<&'a Vfs>,
    tracker_fonts: SchemeFontSet,
    screen_h: u32,
}

impl<'a> HudFontCtx<'a> {
    pub(super) fn new(
        ctx: &egui::Context,
        runtime: &'a mut VguiRuntime,
        vfs: Option<&'a Vfs>,
    ) -> Self {
        Self {
            tracker_fonts: runtime.tracker_scheme.fonts.clone(),
            runtime,
            vfs,
            screen_h: ctx.content_rect().height().round().max(480.0) as u32,
        }
    }
}

/// The HUD and the texts of the engine that lie under every window.
pub(super) fn hud_layer() -> egui::LayerId {
    egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("cs16_authentic_hud"),
    )
}

/// Where no font of the game is there.
const ENGINE_TEXT_FALLBACK: f32 = 14.0;

/// The size of `text` in the font of the engine's own texts.
pub(super) fn hud_measure_engine_text(
    ctx: &egui::Context,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    text: &str,
) -> Vec2 {
    hud_measure_font(ctx, font_ctx, "EngineFont", text, ENGINE_TEXT_FALLBACK)
}

/// A text of the engine with its upper left corner at `at`.
pub(super) fn hud_paint_engine_text(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    at: Pos2,
    text: &str,
    color: Color32,
) {
    let anchor = egui::Align2::LEFT_TOP;
    let fallback = ENGINE_TEXT_FALLBACK;
    hud_paint_text(ctx, painter, font_ctx, anchor, at, text, fallback, color);
}

pub fn draw_cs16_hud(ctx: &egui::Context, sprites: Option<&HudSprites>, hud: &HudView<'_>) {
    draw_cs16_hud_with_extras(ctx, sprites, hud, &HudExtrasContext::default());
}

pub fn draw_cs16_hud_with_extras(
    ctx: &egui::Context,
    sprites: Option<&HudSprites>,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
) {
    draw_cs16_hud_impl(ctx, sprites, hud, extras, None);
}

/// Draw the CS 1.6 HUD using `TrackerScheme.res` `EngineFont` (`VguiFontAtlas`) when `runtime` is provided.
pub fn draw_cs16_hud_with_runtime(
    ctx: &egui::Context,
    sprites: Option<&HudSprites>,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
) {
    let font = HudFontCtx::new(ctx, runtime, vfs);
    draw_cs16_hud_impl(ctx, sprites, hud, extras, Some(font));
}

/// The box of `scr_connectmsg` (hw.dll `0x1024cec0`). The original draws it before the world, which
/// covers it: it is seen in a game with `r_norefresh 1` only.
pub fn draw_connect_message(
    ctx: &egui::Context,
    cvars: &cs_cvar::CVarRegistry,
    runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
) {
    if cvars.get_f32("r_norefresh") == 0.0 {
        return;
    }
    let lines =
        ["scr_connectmsg", "scr_connectmsg1", "scr_connectmsg2"].map(|name| cvars.get_str(name));
    let screen = ctx.content_rect();
    let mut font_ctx = Some(HudFontCtx::new(ctx, runtime, vfs));
    let shown = crate::ui::screen_text::connect_box(lines, screen, |text| {
        hud_measure_engine_text(ctx, &mut font_ctx, text).x
    });
    let Some(shown) = shown else { return };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("cs16_connect_message"),
    ));
    painter.rect_filled(shown, 0.0, Color32::BLACK);
}

fn draw_cs16_hud_impl(
    ctx: &egui::Context,
    sprites: Option<&HudSprites>,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    mut font_ctx: Option<HudFontCtx<'_>>,
) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(hud_layer());
    let state = hud.hud;
    let hud_color = extras.hud_color.chosen(extras.local_team);
    let amber = hud_color.unwrap_or(AMBER);
    let amber_at = |a| Color32::from_rgba_unmultiplied(amber.r(), amber.g(), amber.b(), a);
    if let Some(sp) = sprites {
        sp.sync_gamma(ctx);
    }

    // 1. Night vision overlay and the sniper scope mask (also active in `OBS_IN_EYE == 4`).
    let first_person_view = hud.alive || extras.observer_mode == 4;
    if state.night_vision {
        // `CHudNightVision::Draw` (client.dll 0x1005ce50): one full-screen `FillRGBA(50,225,50,alpha)`
        // with the `nvgadjust` alpha (110 by default). `FillRGBA` adds to the picture. The server
        // switches it off at death and sets it for the player being watched.
        painter.rect_filled(
            screen,
            0.0,
            fill_additive_color(Color32::from_rgb(50, 225, 50), extras.nvg_alpha),
        );
    }
    if first_person_view && hud.scoped {
        draw_sniper_scope(&painter, screen, sprites, extras.scope_line);
    }
    // The server asks for it while the player flies around (client.dll 0x100461f0).
    if state.crosshair != 0
        && extras.observer_crosshair
        && let Some((sheet, rect)) = sprites.and_then(|s| s.observer_crosshair.as_ref())
    {
        paint_crosshair_sprite(&painter, screen, sheet, *rect);
    }
    // The server's screen fade is the renderer's own full-screen pass (`render/screen_fade.rs`,
    // retail blend states), so neither `hud_draw 0` nor the egui layer can skip or approximate it.

    let scale = if screen.width() < 640.0 { 0.5 } else { 1.0 };
    // Retail works in whole pixels: `gHUD.m_iFontHeight` and the width of `number_0`.
    let num_h = sprites
        .and_then(|sp| sp.font_height_for_width(screen.width()))
        .unwrap_or(25.0 * scale);
    let digit_w = sprites.map_or(20.0 * scale, |sp| sp.digit_width(scale));
    let bottom_y = screen.bottom() - (num_h * 0.5).floor() - num_h;
    let flash_on = ((hud.time_sec / 0.1) as i32) % 2 == 0;

    let vis = compute_hud_visibility(
        hud.suit,
        extras.observer_mode,
        state.hidden,
        round_timer_shown(state.bomb),
    );
    let list = extras
        .buckets
        .filter(|b| b.is_open() && vis.weapon_buckets)
        .map(|_| {
            let from = Pos2::new(weapon_list_left(screen), screen.top() + 10.0);
            Rect::from_min_size(from, WEAPON_LIST)
        });
    let marked_dead = state
        .players
        .get(&extras.local_number)
        .is_some_and(|p| p.attrib & 1 != 0);
    let radar = vis.radar && state.health_told && extras.radar_visible && !marked_dead;
    let watching = extras.watched.is_some_and(|watched| {
        let player = state.players.get(&watched.number);
        // The server hides the health of a spectator, and with it the original radar.
        let hidden = state.hidden & HIDEHUD_ALL != 0 || extras.observer_mode != 4;
        !hidden && extras.radar_visible && player.is_some_and(|p| p.attrib & 1 == 0)
    });
    // Before the parts it can be moved under.
    if let Some(settings) = extras.custom_radar.as_ref()
        && (radar || watching)
        && extras.hud_draw
    {
        let vfs = font_ctx.as_ref().and_then(|f| f.vfs);
        let name = custom_radar::draw(&painter, settings, hud, extras, vfs, list);
        if let Some(name) = name {
            let anchor = egui::Align2::CENTER_TOP;
            let (at, fallback) = (name.at, ENGINE_TEXT_FALLBACK);
            hud_paint_text(
                ctx,
                &painter,
                &mut font_ctx,
                anchor,
                at,
                name.text,
                fallback,
                name.color,
            );
        }
    }
    if vis.radar && state.health_told && extras.hud_draw {
        let pain = extras.anim.map_or([0.0; 4], |a| a.pain_fades);
        let cx = screen.center().x;
        let cy = screen.center().y;
        let pain_base = if state.health < 26 {
            Color32::from_rgb(250, 0, 0)
        } else {
            amber
        };
        let r = 135.0 * scale;
        let thick = 6.0 * scale;
        let span = 38.0 * scale;
        for (i, &q) in pain.iter().enumerate() {
            if q <= 0.4 {
                continue;
            }
            let a = (q.max(0.5) * 255.0).clamp(0.0, 255.0) as u8;
            let col = hud_additive_color(pain_base, a);
            if let Some(sp) = sprites
                && let Some(sz) = sp.pain_frame_size(i, scale)
            {
                let pos = match i {
                    0 => Pos2::new(cx - sz.x * 0.5, cy - sz.y * 3.0),
                    1 => Pos2::new(cx + sz.x * 2.0, cy - sz.y * 0.5),
                    2 => Pos2::new(cx - sz.x * 0.5, cy + sz.y * 2.0),
                    _ => Pos2::new(cx - sz.x * 3.0, cy - sz.y * 0.5),
                };
                sp.draw_pain_frame(&painter, i, pos.floor(), scale, col);
            } else {
                let rect = match i {
                    0 => {
                        Rect::from_center_size(Pos2::new(cx, cy - r), Vec2::new(span * 2.0, thick))
                    }
                    1 => {
                        Rect::from_center_size(Pos2::new(cx + r, cy), Vec2::new(thick, span * 2.0))
                    }
                    2 => {
                        Rect::from_center_size(Pos2::new(cx, cy + r), Vec2::new(span * 2.0, thick))
                    }
                    _ => {
                        Rect::from_center_size(Pos2::new(cx - r, cy), Vec2::new(thick, span * 2.0))
                    }
                };
                painter.rect_filled(rect, 0.0, col);
            }
        }
    }

    if !extras.hud_draw {
        return;
    }

    // 2b. `Train` speed indicator and the `BotProgress` bar (client.dll `CHudTrain`, `CCSProgressBar`).
    if (state.hidden & HIDEHUD_ALL) == 0 {
        if state.train_speed != 0
            && let Some(sp) = sprites
        {
            crate::ui::cz_hud::draw_train(
                &painter,
                &sp.train_sprites,
                screen,
                state.train_speed,
                num_h,
                amber,
            );
        }
        if let Some(bar) = state.bot_progress.as_ref()
            && let Some(assets) = sprites.and_then(|sp| sp.bot_progress_assets.as_ref())
            && let Some(layout) =
                crate::ui::cz_hud::bot_progress_layout(&assets.doc, screen, bar.percent)
        {
            crate::ui::cz_hud::paint_bot_progress_boxes(&painter, assets, &layout, hud_color);
            let (title, text) = crate::ui::cz_hud::bot_progress_labels(bar);
            for (rect, label) in [(layout.title, title), (layout.text, text)] {
                hud_paint_text(
                    ctx,
                    &painter,
                    &mut font_ctx,
                    egui::Align2::LEFT_TOP,
                    rect.min,
                    label,
                    14.0 * scale,
                    amber,
                );
            }
        }
    }

    // 3. Bottom-left: health and armor (`640hud7` cross, suit, digits) matching `FUN_1004d9e0` & `FUN_10046f20`.
    if vis.health_armor {
        let hp_alpha = if state.health < 16 {
            255
        } else {
            extras.anim.map_or(100, |a| hud_fade_alpha(a.health_fade))
        };
        let hp_base = if state.health < 26 {
            Color32::from_rgb(250, 0, 0)
        } else {
            amber
        };
        let hp_color = hud_additive_color(hp_base, hp_alpha);
        let armor_alpha = extras.anim.map_or(100, |a| hud_fade_alpha(a.armor_fade));
        let armor_color = hud_additive_color(amber, armor_alpha);
        let health = i32::from(state.health);
        let armor = i32::from(state.armor);
        if let Some(sp) = sprites {
            let cross_w = sp.sprite_size("cross", scale).map_or(24.0 * scale, |s| s.x);
            let (cross_x, digits_x) = health_layout_x(cross_w, digit_w);
            if state.health_told {
                let _ = sp.draw_sprite(
                    &painter,
                    "cross",
                    Pos2::new(screen.left() + cross_x, bottom_y),
                    scale,
                    hp_color,
                );
                sp.draw_hud_number(
                    &painter,
                    Pos2::new(screen.left() + digits_x, bottom_y),
                    DHN_DRAWZERO | DHN_3DIGITS,
                    health,
                    scale,
                    hp_color,
                );
            }
        }
        if let Some(sp) = sprites
            && state.armor_told
        {
            let armor_x = (screen.width() / 5.0).floor();
            let (empty_spr, full_spr) = if state.armor_type == 1 {
                ("suithelmet_empty", "suithelmet_full")
            } else {
                ("suit_empty", "suit_full")
            };
            let suit_h = sp
                .sprite_size(empty_spr, scale)
                .map_or(24.0 * scale, |s| s.y);
            let y_pad = if screen.width() < 640.0 { 1.0 } else { 4.0 };
            let icon_y = bottom_y + y_pad - (suit_h / 6.0).floor();
            let _ = sp.draw_sprite(
                &painter,
                empty_spr,
                Pos2::new(armor_x, icon_y),
                scale,
                armor_color,
            );
            let empty = (100 - armor.min(100)) as f32 * 0.01;
            sp.draw_sprite_skip_rows(
                &painter,
                full_spr,
                Pos2::new(armor_x, icon_y),
                scale,
                armor_color,
                (suit_h / scale * empty).floor(),
            );
            sp.draw_hud_number(
                &painter,
                Pos2::new(armor_x + 24.0 * scale, bottom_y),
                DHN_DRAWZERO | DHN_3DIGITS,
                armor,
                scale,
                armor_color,
            );
        }
        if sprites.is_none() && state.health_told {
            let (cross_x, _) = health_layout_x(24.0 * scale, 20.0 * scale);
            let text_col =
                Color32::from_rgba_unmultiplied(hp_base.r(), hp_base.g(), hp_base.b(), hp_alpha);
            painter.hinted_text(
                Pos2::new(screen.left() + cross_x, bottom_y),
                egui::Align2::LEFT_TOP,
                format!("+ {health:3}    A {armor:3}"),
                FontSpec::monospace(24.0 * scale),
                text_col,
            );
        }
    }

    // 4. Left-margin status icons (`FUN_10065570`) & pulsing hazard icons (`FUN_1004e070`).
    if hud.alive {
        let status_flash = extras.anim.map_or(flash_on, |a| !a.status_flash_red);
        let mut icon_bot = status_icon_anchor_y(screen.center().y, scale);
        if let Some(sp) = sprites {
            // Half the width of the health cross (`client.dll:0x100659e0`).
            let icon_x = sp
                .sprite_size("cross", scale)
                .map_or(12.0 * scale, |s| (s.x * 0.5).floor());
            for (name, icon) in state.status_icons.iter() {
                let Some(col) = status_color(icon, status_flash, amber) else {
                    continue;
                };
                if let Some(sz) = sp.sprite_size(name, scale) {
                    let y = icon_bot - sz.y;
                    let _ = sp.draw_sprite(
                        &painter,
                        name,
                        Pos2::new(icon_x, y),
                        scale,
                        hud_additive_color(col, 255),
                    );
                    icon_bot = y - 5.0 * scale;
                }
            }
            let pulse_a = (((hud.now * 2.0).sin().abs()) * 256.0).clamp(0.0, 255.0) as u8;
            let haz_col = hud_additive_color(amber, pulse_a);
            // The newest hazard icon is the lowest, two icons above the bottom edge; the others move up
            // by one icon each (`client.dll:0x1004f6a0`).
            let mut slots: Vec<usize> = Vec::new();
            if let Some(anim) = extras.anim {
                slots.clone_from(&anim.hazard_order);
            } else {
                for (dmg, started) in &state.damage_history {
                    if hud.now - *started <= 2.5 {
                        for slot in damage_hazard_slots(dmg.bits) {
                            if !slots.contains(&slot) {
                                slots.push(slot);
                            }
                        }
                    }
                }
            }
            let mut y = screen.bottom();
            for (i, &slot) in slots.iter().rev().enumerate() {
                let Some(haz) = sp.hazard_sprite_name(slot, screen.width()) else {
                    continue;
                };
                if let Some(sz) = sp.sprite_size(haz, scale) {
                    y -= if i == 0 { 2.0 * sz.x } else { sz.x };
                    let pos = Pos2::new((sz.y / 8.0).floor(), y);
                    let _ = sp.draw_sprite(&painter, haz, pos, scale, haz_col);
                }
            }
        }
    }

    // 5. The round timer (`FUN_1004dd80` with progressive red blink <= 30s): bottom centre, or top
    // centre for a player without the suit, who has not joined yet.
    let center_x = screen.center().x;
    let digits_wide = if screen.width() < 640.0 { 5.0 } else { 4.0 };
    let timer_x = ((screen.width() - digits_wide * digit_w) * 0.5).floor();
    let colon_w = 4.0 * scale;
    if vis.timer && !extras.spectator_bars && !extras.scoreboard_open {
        let timer_y = if hud.suit { bottom_y } else { 42.0 };
        let rem = state.round_seconds_left(hud.now);
        let secs_total = round_timer_seconds(rem);
        let mins = secs_total / 60;
        let secs = secs_total % 60;
        let panic = if let Some(anim) = extras.anim {
            anim.timer_panic_color
        } else if rem <= 0.0 {
            true
        } else if rem <= 30.0 {
            let iv = if rem < 3.0 {
                0.05
            } else if rem < 6.0 {
                0.1
            } else if rem < 11.0 {
                0.2
            } else if rem < 21.0 {
                0.4
            } else {
                0.8
            };
            ((hud.time_sec / iv) as i32) % 2 == 0
        } else {
            false
        };
        let timer_col = if panic {
            Color32::from_rgb_additive(255, 16, 16)
        } else {
            hud_additive_color(amber, 100)
        };
        let timer_text_col = if panic {
            Color32::from_rgb(255, 16, 16)
        } else {
            amber_at(140)
        };
        if let Some(sp) = sprites {
            let stopwatch_w = sp
                .sprite_size("stopwatch", scale)
                .map_or(24.0 * scale, |s| s.x);
            let _ = sp.draw_sprite(
                &painter,
                "stopwatch",
                Pos2::new(timer_x - stopwatch_w, timer_y),
                scale,
                timer_col,
            );
            let colon_x = sp.draw_hud_number(
                &painter,
                Pos2::new(timer_x, timer_y),
                DHN_DRAWZERO | DHN_2DIGITS,
                mins,
                scale,
                timer_col,
            );
            // `DrawString(":")` is additive like the digits; its font is `CreditsFont`, centred on
            // the 25 px digits (`client.dll:0x100538a0`).
            let colon_h = hud_measure_font(ctx, &mut font_ctx, "CreditsFont", ":", 14.0 * scale).y;
            let colon_y = timer_y - ((colon_h - 25.0) / 2.0).trunc() - 1.0;
            hud_paint_font(
                ctx,
                &painter,
                &mut font_ctx,
                "CreditsFont",
                egui::Align2::LEFT_TOP,
                Pos2::new(colon_x, colon_y),
                ":",
                14.0 * scale,
                timer_col,
            );
            sp.draw_hud_number(
                &painter,
                Pos2::new(colon_x + colon_w, timer_y),
                DHN_DRAWZERO | DHN_2DIGITS | DHN_LEADING_ZERO,
                secs,
                scale,
                timer_col,
            );
        } else {
            painter.hinted_text(
                Pos2::new(center_x, timer_y + 12.0 * scale),
                egui::Align2::CENTER_CENTER,
                format!("{mins}:{secs:02}"),
                FontSpec::monospace(24.0 * scale),
                timer_text_col,
            );
        }
    }
    // `CHudScenarioStatus` (`client.dll:0x10064cc0`): right of the timer's place, also while a planted
    // bomb hides the timer.
    if vis.radar
        && let Some(ref sc) = state.scenario
        && sc.alpha > 0
        && !sc.sprite.is_empty()
    {
        let sc_alpha = extras
            .anim
            .map_or(sc.alpha.max(100), |a| a.scenario_alpha.clamp(0, 255) as u8);
        let sx = timer_x + 5.5 * digit_w + colon_w;
        if let Some(sp) = sprites
            && let Some(sz) = sp.sprite_size(&sc.sprite, scale)
        {
            let pos = Pos2::new(sx.floor(), bottom_y - ((sz.y - num_h) * 0.5).trunc());
            let col = hud_additive_color(amber, sc_alpha);
            let _ = sp.draw_sprite(&painter, &sc.sprite, pos, scale, col);
        } else {
            painter.hinted_text(
                Pos2::new(sx, bottom_y + 12.0 * scale),
                egui::Align2::CENTER_CENTER,
                "[C4]",
                FontSpec::monospace(14.0 * scale),
                amber_at(sc_alpha),
            );
        }
    }

    // 6. Bottom-right: money (`FUN_10043690`) and clip / reserve / weapon ammo icon (`FUN_10043a60`).
    let right_margin = screen.right() - if screen.width() >= 640.0 { 16.0 } else { 12.0 };
    let money_y = screen.bottom() - num_h * if hud.suit { 3.0 } else { 5.0 };
    let money_x = right_margin - digit_w * 5.0;
    let draw_account = |sp: &HudSprites, sign: &str, value: i32, y: f32, col: Color32| {
        let sign_w = sp.sprite_size(sign, scale).map_or(18.0 * scale, |s| s.x);
        let _ = sp.draw_sprite(&painter, sign, Pos2::new(money_x - sign_w, y), scale, col);
        let cells = account_number_cells(value);
        sp.draw_cells(&painter, &cells, Pos2::new(money_x, y), scale, col);
    };
    if vis.money {
        let [mut mr, mut mg, mut mb, _] = amber.to_array();
        let mut ma = 100u8;
        let mut delta_info: Option<(i32, [u8; 3])> = None;

        if let Some(anim) = extras.anim {
            if anim.money_fade > 0.0 {
                let frac = (anim.money_fade / 5.0).clamp(0.0, 1.0);
                let inv = (5.0 - anim.money_fade) / 5.0;
                ma = (frac * 128.0 + 100.0).clamp(100.0, 255.0) as u8;
                // From green after a gain and from red after a loss back to the colour of the HUD.
                let part = |v: u8| inv * f32::from(v);
                if state.money_change > 0 {
                    mg = (part(mg) + frac * 255.0).clamp(0.0, 255.0) as u8;
                    (mr, mb) = (part(mr) as u8, part(mb) as u8);
                } else if state.money_change < 0 {
                    mr = 255 - part(255 - mr) as u8;
                    (mg, mb) = (part(mg) as u8, part(mb) as u8);
                }
            }
            let scaled_main = scale_colors(Color32::from_rgb(mr, mg, mb), ma);
            if state.money_flash && anim.money_delta_fade > 0.0 {
                let d_alpha = ((anim.money_delta_fade / 2.5) * 256.0).clamp(0.0, 255.0) as u8;
                let d_scaled = scale_colors(
                    Color32::from_rgb(scaled_main[0], scaled_main[1], scaled_main[2]),
                    d_alpha,
                );
                delta_info = Some((state.money_change, d_scaled));
            }
            let main_col = money_main_color(anim.money_blink_amt, scaled_main, amber);
            let money_col = Color32::from_rgb_additive(main_col[0], main_col[1], main_col[2]);
            if let Some(sp) = sprites {
                draw_account(sp, "dollar", state.money, money_y, money_col);
            } else {
                painter.hinted_text(
                    Pos2::new(right_margin, money_y),
                    egui::Align2::RIGHT_TOP,
                    format!("$ {}", state.money),
                    FontSpec::monospace(22.0 * scale),
                    Color32::from_rgba_unmultiplied(mr, mg, mb, ma),
                );
            }
            if let Some((delta, d_rgb)) = delta_info {
                let delta_y = money_y - num_h - (num_h * 0.5).floor();
                let d_col = Color32::from_rgb_additive(d_rgb[0], d_rgb[1], d_rgb[2]);
                if let Some(sp) = sprites {
                    let sign_spr = if delta < 0 { "minus" } else { "plus" };
                    draw_account(sp, sign_spr, delta.abs(), delta_y, d_col);
                } else {
                    let da = ((anim.money_delta_fade / 2.5) * 255.0).clamp(0.0, 255.0) as u8;
                    let d_txt_col = Color32::from_rgba_unmultiplied(mr, mg, mb, da);
                    let txt = if delta > 0 {
                        format!("+${delta}")
                    } else {
                        format!("-${}", -delta)
                    };
                    hud_paint_text(
                        ctx,
                        &painter,
                        &mut font_ctx,
                        egui::Align2::RIGHT_TOP,
                        Pos2::new(right_margin, delta_y),
                        &txt,
                        16.0 * scale,
                        d_txt_col,
                    );
                }
            }
        } else {
            let money_col = hud_additive_color(amber, 100);
            if let Some(sp) = sprites {
                draw_account(sp, "dollar", state.money, money_y, money_col);
            } else {
                painter.hinted_text(
                    Pos2::new(right_margin, money_y),
                    egui::Align2::RIGHT_TOP,
                    format!("$ {}", state.money),
                    FontSpec::monospace(22.0 * scale),
                    amber_at(140),
                );
            }
        }
    }

    if vis.ammo
        && let Some(cur) = state.current_weapon
    {
        let reserve = state
            .weapons
            .get(&cur.weapon_id)
            .and_then(|w| state.ammo.get(&w.ammo1_type))
            .copied()
            .unwrap_or(0);
        let ammo_a = extras.anim.map_or(100, |a| ammo_fade_alpha(a.ammo_fade));
        let ammo_amber = hud_additive_color(amber, ammo_a);
        let reserve = i32::from(reserve);
        let clip = i32::from(cur.clip);
        // Retail draws nothing for a weapon without an ammo type (the knife, sent as 255 = -1).
        let has_ammo_type = state
            .weapons
            .get(&cur.weapon_id)
            .is_none_or(|w| (1..128).contains(&w.ammo1_type));
        if let Some(sp) = sprites {
            if has_ammo_type {
                let icon = sp.ammo_icon(cur.weapon_id).map(|(_, r)| r);
                let icon_size = icon.map_or(Vec2::ZERO, |r| Vec2::new(r[2], r[3]) * scale);
                let layout = ammo_layout_x(screen.width(), digit_w, icon_size.x, clip >= 0);
                let flags = DHN_DRAWZERO | DHN_3DIGITS;
                if let Some((clip_x, bar)) = layout.clip {
                    let pos = Pos2::new(clip_x, bottom_y);
                    sp.draw_hud_number(&painter, pos, flags, clip, scale, ammo_amber);
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(bar, bottom_y),
                            Vec2::new((digit_w * 0.1).floor(), num_h),
                        ),
                        0.0,
                        ammo_amber,
                    );
                }
                let pos = Pos2::new(layout.reserve_x, bottom_y);
                let end = sp.draw_hud_number(&painter, pos, flags, reserve, scale, ammo_amber);
                let pos = Pos2::new(end, bottom_y - (icon_size.y / 8.0).floor());
                let _ = sp.draw_ammo_icon(&painter, cur.weapon_id, pos, scale, ammo_amber);
            }
        } else if clip >= 0 {
            painter.hinted_text(
                Pos2::new(right_margin, bottom_y),
                egui::Align2::RIGHT_TOP,
                format!("{clip} | {reserve}"),
                FontSpec::monospace(24.0 * scale),
                amber_at(ammo_a),
            );
        }
    }

    // 6b. Pickup history cards (`CHudAmmo::DrawHistory`, FUN_10046bc0).
    if vis.ammo {
        let max_h = PICKUP_CARD_HEIGHT * scale;
        for (slot, entry) in extras.pickup_history.iter().enumerate() {
            let Some(entry) = entry else {
                continue;
            };
            let Some(alpha) = pickup_history_alpha(hud.now, entry.end_time) else {
                continue;
            };
            let y = pickup_history_slot_y(screen.bottom(), max_h, slot, scale);
            match &entry.kind {
                PickupKind::Weapon { weapon_id } => {
                    let has_ammo = state
                        .weapons
                        .get(weapon_id)
                        .is_none_or(|w| weapon_has_ammo(state, w));
                    let base_col = if has_ammo {
                        amber
                    } else {
                        Color32::from_rgb(255, 16, 16)
                    };
                    let tint = hud_additive_color(base_col, alpha);
                    let wname = state
                        .weapons
                        .get(weapon_id)
                        .map(|w| w.name.as_str())
                        .or_else(|| weapon_name_from_id(*weapon_id));
                    if let (Some(sp), Some(name)) = (sprites, wname)
                        && let Some(sz) = sp.weapon_card_size(name, scale)
                    {
                        let x = screen.right() - sz.x;
                        let _ = sp.draw_weapon_card(&painter, name, Pos2::new(x, y), scale, tint);
                    } else if let Some(name) = wname {
                        let short = name.strip_prefix("weapon_").unwrap_or(name);
                        hud_paint_text(
                            ctx,
                            &painter,
                            &mut font_ctx,
                            egui::Align2::RIGHT_TOP,
                            Pos2::new(screen.right() - 10.0 * scale, y),
                            short,
                            14.0 * scale,
                            Color32::from_rgba_unmultiplied(
                                base_col.r(),
                                base_col.g(),
                                base_col.b(),
                                alpha,
                            ),
                        );
                    }
                }
                PickupKind::Ammo { ammo_id, amount } => {
                    let tint = hud_additive_color(amber, alpha);
                    let wid = state
                        .weapons
                        .values()
                        .find(|w| w.ammo1_type == *ammo_id)
                        .map(|w| w.weapon_id);
                    let icon_x = screen.right() - 24.0 * scale;
                    if let (Some(sp), Some(w)) = (sprites, wid) {
                        let _ = sp.draw_ammo_icon(&painter, w, Pos2::new(icon_x, y), scale, tint);
                    }
                    // The count is a string that ends at the icon (`DrawHudStringReverse`,
                    // `client.dll:0x10053d70`, `hw.dll:0x10230ab0`), additive like the icon.
                    hud_paint_font(
                        ctx,
                        &painter,
                        &mut font_ctx,
                        "CreditsFont",
                        egui::Align2::RIGHT_TOP,
                        Pos2::new(icon_x, y),
                        &amount.to_string(),
                        12.0 * scale,
                        tint,
                    );
                }
                PickupKind::Item { classname } => {
                    let tint = hud_additive_color(amber, alpha);
                    if let Some(sp) = sprites
                        && let Some(sz) = sp.sprite_size(classname, scale)
                    {
                        let x = screen.right() - sz.x - 10.0 * scale;
                        let _ = sp.draw_sprite(&painter, classname, Pos2::new(x, y), scale, tint);
                    }
                }
            }
        }
    }

    // 7. Top-left: the radar of the teammates the server reports (`Radar`) and the bomb.
    if radar && extras.custom_radar.is_none() {
        draw_radar_with_extras(&painter, sprites, hud, extras, scale);
    }

    // 8. Top-centre: weapon buckets & cards (`CHudAmmo::DrawWList`, `FUN_10044840` & `FUN_10043f50`).
    if let Some(b) = extras.buckets.filter(|b| b.is_open())
        && vis.weapon_buckets
    {
        let start_x = weapon_list_left(screen);
        let top_y = screen.top() + 10.0;
        let bits = hud.owned.iter().fold(0, |b, id| b | 1u32 << (id & 31));
        let sel_slot = b.open_slot(state, bits).map_or(0, |s| s + 1);
        let mut slot_x = start_x;
        for slot in 1..=5u8 {
            let mut slot_weapons: Vec<_> = state
                .weapons
                .values()
                .filter(|w| w.slot + 1 == slot && hud.owned.contains(&w.weapon_id))
                .collect();
            slot_weapons.sort_by_key(|w| w.position);

            let (bw, bh) = sprites
                .and_then(|sp| sp.sprite_size(&format!("bucket{slot}"), scale))
                .map_or((20.0 * scale, 20.0 * scale), |s| (s.x, s.y));
            let card_w = slot_weapons
                .first()
                .and_then(|w| sprites.and_then(|sp| sp.weapon_card_size(&w.name, scale)))
                .map_or(170.0 * scale, |s| s.x);
            let col_w = if slot == sel_slot && !slot_weapons.is_empty() {
                card_w
            } else {
                bw
            };

            if let Some(sp) = sprites {
                let _ = sp.draw_sprite(
                    &painter,
                    &format!("bucket{slot}"),
                    Pos2::new(slot_x, top_y),
                    scale,
                    hud_additive_color(amber, 255),
                );
            }

            let mut wy = top_y + bh;
            if slot == sel_slot && !slot_weapons.is_empty() {
                for w in &slot_weapons {
                    let has_ammo = weapon_has_ammo(state, w);
                    let base_rgb = if has_ammo {
                        amber
                    } else {
                        Color32::from_rgb(255, 16, 16)
                    };
                    let a = if has_ammo { 192 } else { 128 };
                    let tint = hud_additive_color(base_rgb, a);
                    let is_hi = b.selected() == Some(w.weapon_id);
                    let card_h = sprites
                        .and_then(|sp| sp.weapon_card_size(&w.name, scale))
                        .map_or(45.0 * scale, |s| s.y);
                    if let Some(sp) = sprites {
                        if is_hi {
                            let _ = sp.draw_sprite(
                                &painter,
                                "selection",
                                Pos2::new(slot_x, wy),
                                scale,
                                tint,
                            );
                            if sp
                                .draw_weapon_card_selected(
                                    &painter,
                                    &w.name,
                                    Pos2::new(slot_x, wy),
                                    scale,
                                    tint,
                                )
                                .is_none()
                            {
                                let _ = sp.draw_weapon_card(
                                    &painter,
                                    &w.name,
                                    Pos2::new(slot_x, wy),
                                    scale,
                                    tint,
                                );
                            }
                        } else {
                            let _ = sp.draw_weapon_card(
                                &painter,
                                &w.name,
                                Pos2::new(slot_x, wy),
                                scale,
                                tint,
                            );
                        }
                    } else {
                        let box_r = Rect::from_min_size(
                            Pos2::new(slot_x, wy),
                            Vec2::new(col_w, 22.0 * scale),
                        );
                        painter.rect_filled(box_r, 0.0, tint);
                        let short = w.name.strip_prefix("weapon_").unwrap_or(&w.name);
                        crate::ui::vgui2::fallback_text::paint(
                            &painter,
                            ctx,
                            egui::Align2::CENTER_CENTER,
                            box_r.center(),
                            short,
                            11.5 * scale,
                            if is_hi { Color32::WHITE } else { amber },
                        );
                    }
                    if w.ammo1_max > 0 && w.ammo1_type != 255 {
                        let res = state.ammo.get(&w.ammo1_type).copied().unwrap_or(0);
                        if res > 0 {
                            let bar_w = 20.0 * scale;
                            let bar_h = 4.0 * scale;
                            let bx = slot_x + bar_w * 0.5;
                            let end_x = draw_ammo_bar(
                                &painter,
                                bx,
                                wy + 3.0 * scale,
                                bar_w,
                                bar_h,
                                f32::from(res) / f32::from(w.ammo1_max.max(1)),
                                amber,
                            );
                            if w.ammo2_max > 0 && w.ammo2_type != 255 {
                                let res2 = state.ammo.get(&w.ammo2_type).copied().unwrap_or(0);
                                draw_ammo_bar(
                                    &painter,
                                    end_x + 5.0 * scale,
                                    wy + 3.0 * scale,
                                    bar_w,
                                    bar_h,
                                    f32::from(res2) / f32::from(w.ammo2_max.max(1)),
                                    amber,
                                );
                            }
                        }
                    }
                    wy += card_h + 5.0 * scale;
                }
            } else {
                for w in &slot_weapons {
                    let has_ammo = weapon_has_ammo(state, w);
                    let col = if has_ammo {
                        fill_additive_color(amber, 128)
                    } else {
                        fill_additive_color(Color32::from_rgb(255, 16, 16), 96)
                    };
                    painter.rect_filled(
                        Rect::from_min_size(Pos2::new(slot_x, wy), Vec2::new(bw, bh)),
                        0.0,
                        col,
                    );
                    wy += bh + 5.0 * scale;
                }
            }
            slot_x += col_w + 5.0 * scale;
        }
    }

    // 9. Top-right: flashlight icon + clipped battery sprite (`FUN_1004a0a0`), then killfeed. The
    // icon is there with the light off and a full battery too: `mp_flashlight 0` hides it.
    let show_flashlight = hud.suit
        && extras.observer_mode == 0
        && !extras.window_open
        && (state.hidden & (HIDEHUD_FLASHLIGHT | HIDEHUD_ALL)) == 0;
    if show_flashlight {
        let flash_a = if state.flashlight_on { 225 } else { 100 };
        let flash_base = if state.flash_battery < 20 {
            Color32::from_rgb(255, 16, 16)
        } else {
            amber
        };
        let flash_col = hud_additive_color(flash_base, flash_a);
        let frac = (f32::from(state.flash_battery) / 100.0).clamp(0.0, 1.0);
        if let Some(sp) = sprites
            && let Some(empty_sz) = sp.sprite_size("flash_empty", scale)
        {
            let full_h = sp
                .sprite_size("flash_full", scale)
                .map_or(empty_sz.y, |s| s.y);
            let fy = screen.top() + (full_h * 0.5).floor();
            let fx = screen.right() - empty_sz.x * 1.5;
            let _ = sp.draw_sprite(&painter, "flash_empty", Pos2::new(fx, fy), scale, flash_col);
            if state.flashlight_on {
                let _ = sp.draw_sprite(
                    &painter,
                    "flash_beam",
                    Pos2::new(screen.right() - empty_sz.x * 0.5, fy),
                    scale,
                    flash_col,
                );
            }
            sp.draw_sprite_skip_columns(
                &painter,
                "flash_full",
                Pos2::new(fx, fy),
                scale,
                flash_col,
                ((1.0 - frac) * empty_sz.x / scale).floor(),
            );
        } else {
            let fx = screen.right() - 48.0 * scale;
            let fy = 14.0 * scale;
            let bar_w = 34.0 * scale;
            let bar_h = 4.0 * scale;
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(fx, fy + 24.0 * scale),
                    Vec2::new(bar_w * frac, bar_h),
                ),
                0.0,
                flash_col,
            );
        }
    }

    paint_death_notices(
        ctx,
        &painter,
        &mut font_ctx,
        sprites,
        hud,
        extras,
        screen,
        scale,
    );

    // 10. The bar of planting and defusing (`CHudProgressBar::Draw`, client.dll `0x1004dc20`).
    let times = match extras.anim {
        Some(anim) => anim.bar,
        None => state.bar.map(|bar| bar_times(&bar, bar.started_at as f32)),
    };
    if let Some(filled) = times.and_then(|times| bar_filled(times, hud.now as f32, screen.width()))
    {
        let (at, wide) = bar_place(screen);
        let fill = |x: f32, y: f32, w: f32, h: f32, alpha| {
            let min = at + Vec2::new(x, y);
            let color = hud_additive_color(amber, alpha);
            painter.rect_filled(Rect::from_min_size(min, Vec2::new(w, h)), 0.0, color);
        };
        fill(0.0, 0.0, 1.0, BAR_TALL, 80);
        fill(wide - 1.0, 0.0, 1.0, BAR_TALL, 80);
        fill(1.0, 0.0, wide - 2.0, 1.0, 80);
        fill(1.0, BAR_TALL - 1.0, wide - 2.0, 1.0, 80);
        fill(2.0, 2.0, filled, BAR_TALL - 4.0, 160);
    }

    // 10b. The name in the crosshair (`CHudStatusBar::Draw`, client.dll `0x10065a30`).
    if extras.observer_mode == 0
        && let Some((named, line)) = format_status_bar(state, hud.names, extras.titles, extras.loc)
    {
        let color = named.map_or(hud_color.unwrap_or(STATUS_BAR_COLOR), |number| {
            chat_team_color(state.players.get(&number).map(|p| p.team.as_str()))
        });
        let fallback = 13.0 * scale;
        let at = if extras.hud_centerid == 0.0 {
            Vec2::new(10.0, screen.height() - (num_h * 2.75).trunc())
        } else {
            let width = hud_measure_text(ctx, &painter, &mut font_ctx, &line, fallback).x;
            let line_h = hud_line_height(ctx, &mut font_ctx, fallback);
            Vec2::new(
                ((screen.width() - width).trunc().max(2.0) * 0.5).trunc(),
                ((screen.height() * 0.5).trunc() + line_h * extras.hud_centerid).trunc(),
            )
        };
        hud_paint_text(
            ctx,
            &painter,
            &mut font_ctx,
            egui::Align2::LEFT_TOP,
            screen.min + at,
            &line,
            fallback,
            color,
        );
    }

    // 11. Centre text (`HUD_PRINTCENTER`, the centre print).
    if let Some(raw_center) = hud.center {
        let resolved_center = if raw_center.contains('#') {
            crate::hudtext::format_screen_text(raw_center, &[], extras.loc, extras.titles)
        } else {
            raw_center.to_string()
        };
        paint_center_text(ctx, &painter, &mut font_ctx, screen, &resolved_center);
    }

    // 11b. `HudText` (`Legacy_CreditsFont`) and `HudTextArgs` / `HudTextPro` (`CreditsFont`). A name
    // without a `titles.txt` entry shows nothing.
    for entry in &state.hud_texts {
        let title = extras.titles.and_then(|t| t.get(&entry.text));
        let (message, text) = if entry.source == HudTextSource::ClientHint {
            let text =
                crate::hudtext::format_screen_text(&entry.text, &entry.args, extras.loc, None);
            (hud_message::hint(&entry.text, 6.0), text)
        } else if let Some(title) = title {
            (
                hud_message::from_title(&entry.text, title, entry.style != 0),
                format_hud_text_entry(&entry.text, &entry.args, extras.titles, extras.loc),
            )
        } else {
            continue;
        };
        let font = if entry.source == HudTextSource::HudText {
            "Legacy_CreditsFont"
        } else {
            "CreditsFont"
        };
        let elapsed = hud.now as f32 - entry.received_at as f32;
        paint_hud_message(
            ctx,
            &painter,
            &mut font_ctx,
            font,
            screen,
            &message,
            &text,
            elapsed,
        );
    }

    // 12. Chat at the lower left.
    if extras.hud_saytext_internal {
        let normal_col = Color32::from_rgb(
            extras.con_color[0],
            extras.con_color[1],
            extras.con_color[2],
        );
        let fallback = 13.0 * scale;
        let plain_lines: Vec<HudChatEntry>;
        let entries: &[HudChatEntry] = if let Some(entries) = extras.chat_entries {
            entries
        } else {
            plain_lines = hud
                .chat
                .iter()
                .map(|line| HudChatEntry {
                    text: line.clone(),
                    ..HudChatEntry::default()
                })
                .collect();
            &plain_lines
        };
        let max_width = screen.width() - 40.0 - CHAT_LEFT;
        let mut blocks: Vec<Vec<Vec<SayTextSpan>>> = Vec::new();
        for entry in entries {
            let team_col = chat_team_color(entry.team.as_deref());
            let spans = say_text_spans(entry, normal_col, team_col, CHAT_GREEN_COLOR);
            let mut width = |t: &str| hud_measure_text(ctx, &painter, &mut font_ctx, t, fallback).x;
            blocks.push(wrap_spans(spans, normal_col, max_width, &mut width));
        }
        // The parts of a broken line leave together.
        while blocks.len() > 1 && blocks.iter().map(Vec::len).sum::<usize>() > CHAT_LINES {
            blocks.remove(0);
        }
        let line_h = hud_line_height(ctx, &mut font_ctx, fallback);
        let mut y = screen.top() + chat_top(screen.height(), num_h, line_h, extras.chat_over_bar);
        for line in blocks.iter().flatten().take(CHAT_LINES) {
            let mut x = screen.left() + CHAT_LEFT;
            for span in line {
                hud_paint_text(
                    ctx,
                    &painter,
                    &mut font_ctx,
                    egui::Align2::LEFT_TOP,
                    Pos2::new(x, y),
                    &span.text,
                    fallback,
                    span.color,
                );
                x += hud_measure_text(ctx, &painter, &mut font_ctx, &span.text, fallback).x;
            }
            y += line_h;
        }
    }

    // 12b. `TE_TEXTMESSAGE` goes to `HudText`; the director's texts use the other font.
    for (place, text, since) in state.screen_texts.shown() {
        let font = match place {
            TextPlace::Channel(_) => "Legacy_CreditsFont",
            TextPlace::Director(_) => "CreditsFont",
        };
        paint_hud_message(
            ctx,
            &painter,
            &mut font_ctx,
            font,
            screen,
            text,
            &shown_text(&text.text, extras.loc),
            (hud.now - since) as f32,
        );
    }

    // Spectator bars are drawn exclusively by `SpectatorVguiUi` (`Spectator.res`).
}

fn hud_measure_text(
    ctx: &egui::Context,
    _painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    text: &str,
    fallback_size: f32,
) -> Vec2 {
    hud_measure_font(ctx, font_ctx, "EngineFont", text, fallback_size)
}

/// Distance of the lines of `EngineFont` text.
fn hud_line_height(
    ctx: &egui::Context,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    fallback_size: f32,
) -> f32 {
    font_ctx
        .as_mut()
        .filter(|fc| fc.vfs.is_some())
        .and_then(|fc| {
            fc.runtime.font_atlas.font_tall(
                fc.vfs,
                &fc.tracker_fonts,
                "tracker",
                "EngineFont",
                fc.screen_h,
            )
        })
        .unwrap_or_else(|| hud_measure_font(ctx, font_ctx, "EngineFont", "Ay", fallback_size).y)
}

fn hud_measure_font(
    ctx: &egui::Context,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    font: &str,
    text: &str,
    fallback_size: f32,
) -> Vec2 {
    if let Some(fc) = font_ctx.as_mut()
        && fc.vfs.is_some()
    {
        let m = fc.runtime.font_atlas.measure_text(
            ctx,
            fc.vfs,
            &fc.tracker_fonts,
            "tracker",
            font,
            fc.screen_h,
            text,
        );
        if m.x > 0.5 && m.y > 0.5 {
            return m;
        }
    }
    crate::ui::vgui2::fallback_text::measure(ctx, text, fallback_size)
}

fn rect_for_anchored_pos(anchor: egui::Align2, pos: Pos2, size: Vec2) -> (TextAlignment, Rect) {
    let w = size.x.max(4.0);
    let h = size.y.max(4.0);
    let x = match anchor.x() {
        egui::Align::LEFT => pos.x,
        egui::Align::Center => pos.x - w * 0.5,
        egui::Align::RIGHT => pos.x - w,
    };
    let y = match anchor.y() {
        egui::Align::TOP => pos.y,
        egui::Align::Center => pos.y - h * 0.5,
        egui::Align::BOTTOM => pos.y - h,
    };
    let align = match (anchor.x(), anchor.y()) {
        (egui::Align::LEFT, egui::Align::TOP) => TextAlignment::NorthWest,
        (egui::Align::Center, egui::Align::TOP) => TextAlignment::North,
        (egui::Align::RIGHT, egui::Align::TOP) => TextAlignment::NorthEast,
        (egui::Align::LEFT, egui::Align::Center) => TextAlignment::West,
        (egui::Align::Center, egui::Align::Center) => TextAlignment::Center,
        (egui::Align::RIGHT, egui::Align::Center) => TextAlignment::East,
        (egui::Align::LEFT, egui::Align::BOTTOM) => TextAlignment::SouthWest,
        (egui::Align::Center, egui::Align::BOTTOM) => TextAlignment::South,
        (egui::Align::RIGHT, egui::Align::BOTTOM) => TextAlignment::SouthEast,
    };
    (align, Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)))
}

#[allow(clippy::too_many_arguments)]
fn hud_paint_text(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    anchor: egui::Align2,
    pos: Pos2,
    text: &str,
    fallback_size: f32,
    color: Color32,
) {
    hud_paint_font(
        ctx,
        painter,
        font_ctx,
        "EngineFont",
        anchor,
        pos,
        text,
        fallback_size,
        color,
    );
}

#[allow(clippy::too_many_arguments)]
fn hud_paint_font(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    font: &str,
    anchor: egui::Align2,
    pos: Pos2,
    text: &str,
    fallback_size: f32,
    color: Color32,
) {
    if text.is_empty() {
        return;
    }
    if let Some(fc) = font_ctx.as_mut()
        && fc.vfs.is_some()
    {
        let m = fc.runtime.font_atlas.measure_text(
            ctx,
            fc.vfs,
            &fc.tracker_fonts,
            "tracker",
            font,
            fc.screen_h,
            text,
        );
        if m.y > 0.5 {
            let (align, rect) = rect_for_anchored_pos(anchor, pos, m);
            fc.runtime.font_atlas.paint_text(
                painter,
                ctx,
                fc.vfs,
                &fc.tracker_fonts,
                "tracker",
                font,
                fc.screen_h,
                rect,
                text,
                color,
                VguiTextDrawOpts {
                    align,
                    process_hotkey: false,
                    proportional_scale: false,
                },
            );
            return;
        }
    }
    crate::ui::vgui2::fallback_text::paint_shadowed(
        painter,
        ctx,
        anchor,
        pos,
        text,
        fallback_size,
        color,
    );
}

/// Centre print of a `TextMsg` (client.dll 0x10058d60): lines from 35 % of the height down, each
/// centred by itself. The shadow belongs to the font.
fn paint_center_text(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    screen: Rect,
    text: &str,
) {
    const FONT: &str = "EngineFont";
    let fallback = 16.0 * (screen.height() / 768.0).clamp(0.85, 1.45);
    let (origin, color) = center_print_layout(screen);
    let line_h = hud_line_height(ctx, font_ctx, fallback);
    let mut y = origin.y.floor();
    // A carriage return ends a line, a line feed is nothing (client.dll 0x10058d60).
    let text = text.replace('\n', "");
    for line in text.trim_end_matches('\r').split('\r') {
        let size = hud_measure_font(ctx, font_ctx, FONT, line, fallback);
        let x = (screen.width() * 0.5 - size.x * 0.5).trunc() + screen.left();
        hud_paint_font(
            ctx,
            painter,
            font_ctx,
            FONT,
            egui::Align2::LEFT_TOP,
            Pos2::new(x, y),
            line,
            fallback,
            color,
        );
        y += line_h;
    }
}

/// Draws a titled message at `elapsed` seconds (client.dll 0x10037090). The text is added to the
/// picture.
#[allow(clippy::too_many_arguments)]
fn paint_hud_message(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    font: &str,
    screen: Rect,
    message: &ScreenText,
    text: &str,
    elapsed: f32,
) {
    if text.is_empty() || elapsed > message.duration() {
        return;
    }
    let fallback = 14.0 * (screen.height() / 768.0).clamp(0.85, 1.45);
    let mut width = |text: &str| {
        if text.is_empty() {
            0.0
        } else {
            hud_measure_font(ctx, font_ctx, font, text, fallback).x
        }
    };
    let widths: Vec<f32> = text.split('\n').map(&mut width).collect();
    let block = widths.iter().copied().fold(0.0, f32::max);
    let line_h = hud_measure_font(ctx, font_ctx, font, "Ay", fallback).y;
    let height = line_h * widths.len() as f32;
    let colors = hud_message::colors(message, text.chars().count(), elapsed);
    let additive = |[r, g, b]: [u8; 3]| Color32::from_rgb_additive(r, g, b);
    let mut y = message_start(message.position[1], screen.height(), height, height) + screen.top();
    let mut index = 0;
    for (line, line_w) in text.split('\n').zip(widths) {
        let start = message_start(message.position[0], screen.width(), line_w, block);
        let mut x = start + screen.left();
        let mut rest = line;
        while !rest.is_empty() {
            // Characters of one colour are drawn together.
            let color = colors[index];
            let mut run = rest.len();
            for (at, _) in rest.char_indices() {
                if colors[index] != color {
                    run = at;
                    break;
                }
                index += 1;
            }
            let (part, tail) = rest.split_at(run);
            for (visible, color) in [
                (hud_message::flickers(message, elapsed), message.color2),
                (color != [0; 3], color),
            ] {
                if visible {
                    hud_paint_font(
                        ctx,
                        painter,
                        font_ctx,
                        font,
                        egui::Align2::LEFT_TOP,
                        Pos2::new(x, y),
                        part.trim_end_matches('\r'),
                        fallback,
                        additive(color),
                    );
                }
            }
            x += hud_measure_font(ctx, font_ctx, font, part, fallback).x;
            rest = tail;
        }
        y += line_h;
    }
}

/// Name colour of a team number in the kill feed (client.dll 0x10048180).
fn killfeed_team_color(team: u8) -> Color32 {
    match team {
        1 => Color32::from_rgb(255, 63, 63),
        2 => TEAM_CT_COLOR,
        3 => Color32::from_rgb(255, 178, 0),
        4 => Color32::from_rgb(153, 255, 153),
        _ => Color32::from_rgb(204, 204, 204),
    }
}

/// Colour of the account number: odd `BlinkAcct` phases flash in the full amber of the HUD
/// (`client.dll:0x100438ac`).
fn money_main_color(blink_amt: i32, normal: [u8; 3], amber: Color32) -> [u8; 3] {
    if blink_amt > 0 && (blink_amt & 1) != 0 {
        [amber.r(), amber.g(), amber.b()]
    } else {
        normal
    }
}

/// The weapon sprite of a `DeathMsg` weapon name (`d_<name>` in `hud.txt`).
fn killfeed_sprite_name(weapon: &str) -> String {
    let w = weapon.to_ascii_lowercase();
    match w.as_str() {
        "mp5" => "d_mp5navy".to_string(),
        "glock" => "d_glock18".to_string(),
        "grenade" | "hegrenade" => "d_grenade".to_string(),
        "" | "world" | "worldspawn" | "trigger_hurt" | "env_explosion" => "d_skull".to_string(),
        // Train kills: the game DLL strips `func_` from the inflictor classname and
        // `hud.txt` ships `d_tracktrain`.
        "train" | "tracktrain" | "func_train" | "func_tracktrain" => "d_tracktrain".to_string(),
        other => format!("d_{other}"),
    }
}

/// The kill feed (`CHudDeathNotice::Draw`, client.dll 0x10047d70).
#[allow(clippy::too_many_arguments)]
fn paint_death_notices(
    ctx: &egui::Context,
    painter: &egui::Painter,
    font_ctx: &mut Option<HudFontCtx<'_>>,
    sprites: Option<&HudSprites>,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    screen: Rect,
    scale: f32,
) {
    let units = |n: f32| (n * screen.height() / 480.0).trunc();
    let (row, right, gap) = (units(16.0), units(12.0), units(5.0));
    // The feed of a spectator starts under the top bar (`0x1002e390`). `Spectator.res` makes that
    // bar 66 units high; its own layout makes it 64 (`0x100af740`), but only when the bar is
    // painted for the first time, which is after the feed of that picture.
    let laid_out = egui::Id::unique("spectator top bar laid out");
    let top = units(if extras.observer_mode == 0 {
        32.0
    } else if ctx.data(|d| d.get_temp(laid_out).unwrap_or(false)) {
        64.0
    } else {
        66.0
    });
    if extras.spectator_bars {
        ctx.data_mut(|d| d.insert_temp(laid_out, true));
    }
    let fallback = (12.5 * scale).clamp(12.0, 17.0);
    let name_of = |kept: &Option<String>, slot: u8| match slot.checked_sub(1) {
        Some(index) => kept
            .as_ref()
            .or_else(|| hud.names.get(&index))
            .cloned()
            .unwrap_or_else(|| format!("player {slot}")),
        None => String::new(),
    };
    let shown = filter_active_death_notices(
        hud.feed,
        extras.death_times,
        hud.now,
        extras.hud_deathnotice_time,
    );
    for (i, entry) in shown.into_iter().enumerate() {
        let y = screen.top() + top + i as f32 * row;
        let rgb = if entry.weapon.eq_ignore_ascii_case("teammate") {
            Color32::from_rgb(10, 240, 10)
        } else {
            Color32::from_rgb(255, 80, 0)
        };
        let victim = name_of(&entry.victim_name, entry.victim);
        let named = killfeed_sprite_name(&entry.weapon);
        let mut icons = Vec::with_capacity(2);
        if let Some(sp) = sprites {
            icons.extend(
                [named.as_str(), "d_skull"]
                    .into_iter()
                    .find_map(|name| Some((name, sp.sprite_size(name, scale)?.x))),
            );
            if entry.headshot {
                icons.extend(
                    sp.sprite_size("d_headshot", scale)
                        .map(|s| ("d_headshot", s.x)),
                );
            }
        }
        // Without the sprites the weapon is written out.
        let written = if icons.is_empty() {
            let head = if entry.headshot { " [HS]" } else { "" };
            format!("[{}]{head}", entry.weapon)
        } else {
            String::new()
        };
        let mut width = |text: &str| {
            if text.is_empty() {
                0.0
            } else {
                hud_measure_text(ctx, painter, font_ctx, text, fallback).x
            }
        };
        let victim_x = screen.right() - right - width(&victim);
        let icon_x = victim_x
            - icons.iter().map(|(_, w)| w + gap).sum::<f32>()
            - if written.is_empty() {
                0.0
            } else {
                width(&written) + gap
            };
        let mut texts = vec![
            (victim_x, victim, killfeed_team_color(entry.victim_team)),
            (icon_x, written, rgb),
        ];
        if entry.killer != 0 && entry.killer != entry.victim {
            let killer = name_of(&entry.killer_name, entry.killer);
            let x = icon_x - gap - width(&killer);
            texts.push((x, killer, killfeed_team_color(entry.killer_team)));
        }
        if let Some(sp) = sprites {
            let mut x = icon_x;
            for (name, w) in icons {
                let tint = Color32::from_rgb_additive(rgb.r(), rgb.g(), rgb.b());
                let _ = sp.draw_sprite(painter, name, Pos2::new(x, y), scale, tint);
                x += w + gap;
            }
        }
        for (x, text, color) in texts {
            hud_paint_text(
                ctx,
                painter,
                font_ctx,
                egui::Align2::LEFT_TOP,
                Pos2::new(x, y),
                &text,
                fallback,
                color,
            );
        }
    }
}

/// How much ammo is left: green, and the rest in the colour of the HUD.
fn draw_ammo_bar(
    painter: &egui::Painter,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frac: f32,
    amber: Color32,
) -> f32 {
    let f = frac.clamp(0.0, 1.0);
    let mut cx = x;
    let mut rem_w = w;
    if f > 0.0 {
        let fw = (w * f).floor().max(1.0);
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(cx, y), Vec2::new(fw, h)),
            0.0,
            fill_additive_color(Color32::from_rgb(0, 160, 0), 255),
        );
        cx += fw;
        rem_w -= fw;
    }
    if rem_w > 0.0 {
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(cx, y), Vec2::new(rem_w, h)),
            0.0,
            fill_additive_color(amber, 128),
        );
    }
    cx + rem_w
}

/// GoldSrc `CHudRadar::DrawRadarDot` (`client.dll` `FUN_1004efe0`) using additive filled rects.
#[allow(clippy::too_many_arguments)]
fn draw_radar_dot(
    painter: &egui::Painter,
    x: i32,
    y: i32,
    dz: f32,
    size: i32,
    flags: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) {
    let col = fill_additive_color(Color32::from_rgb(r, g, b), a);
    if col == Color32::TRANSPARENT {
        return;
    }
    let rect = |rx: i32, ry: i32, rw: i32, rh: i32| {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(rx as f32, ry as f32),
                Vec2::new(rw.max(1) as f32, rh.max(1) as f32),
            ),
            0.0,
            col,
        );
    };
    if (flags & 4) != 0 {
        rect(x - 3, y - 3, size + 3, size + 3);
        return;
    }
    if dz < -128.0 {
        let clamped = (-dz).min(3096.0);
        let len = size * 2 + (clamped / 400.0) as i32;
        rect(x, y, 1, len);
        rect(x - 2, y + len, 5, 1);
        return;
    }
    if dz > 128.0 {
        let clamped = dz.min(3096.0);
        let len = size * 2 + (clamped / 400.0) as i32;
        rect(x - 2, y, 5, 1);
        rect(x, y + 1, 1, len - 1);
        return;
    }
    if (flags & 9) == 9 {
        for (ox, oy) in [(0, 0), (-2, -2), (-2, 2), (2, -2), (2, 2)] {
            rect(x + ox, y + oy, size, size);
        }
        return;
    }
    if (flags & 3) != 0 {
        rect(x - 1, y - 1, size + 1, size + 1);
        return;
    }
    rect(x, y, size, size);
}

fn draw_radar_with_extras(
    painter: &egui::Painter,
    sprites: Option<&HudSprites>,
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    scale: f32,
) {
    let box_size_i = if scale < 0.75 { 64 } else { 128 };
    let box_size = box_size_i as f32;
    let radius = box_size * 0.5;
    let center = Pos2::new(radius, radius);
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(box_size));

    if extras.cl_radartype {
        if let Some(tex) = sprites.and_then(|s| s.radar_opaque_tex.as_ref()) {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::from_rgb(200, 200, 200),
            );
        } else {
            painter.circle_filled(
                center,
                radius,
                Color32::from_rgba_unmultiplied(12, 16, 12, 232),
            );
            if let Some(ov) = extras.overview {
                let uv = ov.spec.world_to_overview_uv([hud.origin.x, hud.origin.y]);
                let span = 0.14f32;
                let uv_rect = Rect::from_min_max(
                    Pos2::new(
                        (uv[0] - span).clamp(0.0, 1.0 - span * 2.0),
                        (uv[1] - span).clamp(0.0, 1.0 - span * 2.0),
                    ),
                    Pos2::new(
                        (uv[0] + span).clamp(span * 2.0, 1.0),
                        (uv[1] + span).clamp(span * 2.0, 1.0),
                    ),
                );
                painter.image(
                    ov.texture.id(),
                    rect,
                    uv_rect,
                    Color32::from_rgba_unmultiplied(190, 225, 190, 150),
                );
            }
            painter.circle_stroke(
                center,
                radius - 0.5,
                Stroke::new(1.5, Color32::from_rgb(200, 200, 200)),
            );
        }
    } else if let Some(tex) = sprites.and_then(|s| s.radar_tex.as_ref()) {
        let [w, h] = tex.size;
        paint_sprite_quad(
            painter,
            tex,
            [0.0, 0.0, w, h],
            Pos2::ZERO,
            box_size / w.max(1.0),
            Color32::from_rgb_additive(25, 75, 25),
        );
    } else {
        painter.circle_filled(
            center,
            radius,
            Color32::from_rgba_unmultiplied(25, 75, 25, 155),
        );
        painter.circle_stroke(
            center,
            radius - 0.5,
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(90, 215, 90, 195)),
        );
        let cone_col = Color32::from_rgba_unmultiplied(165, 255, 165, 120);
        let diag = radius * 0.707;
        painter.line_segment(
            [center, Pos2::new(center.x - diag, center.y - diag)],
            Stroke::new(1.0, cone_col),
        );
        painter.line_segment(
            [center, Pos2::new(center.x + diag, center.y - diag)],
            Stroke::new(1.0, cone_col),
        );
    }

    let (fwd, right, _) = cs_pm::pm::math::angle_vectors(Vec3::new(0.0, hud.yaw_deg, 0.0));
    let radar_range = if box_size_i <= 64 { 1024.0 } else { 2048.0 };
    let dot_sz = if box_size_i <= 64 { 1 } else { 2 };
    let half = box_size_i / 2;
    let blip_xy = |pos: Vec3| -> Option<(i32, i32)> {
        let dx = pos.x - hud.origin.x;
        let dy = pos.y - hud.origin.y;
        let d2 = Vec3::new(dx, dy, 0.0);
        let mut rx = d2.dot(right);
        let mut ry = -d2.dot(fwd);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > radar_range {
            let factor = dist / radar_range;
            rx /= factor;
            ry /= factor;
        }
        let ix = half + (rx * 0.03125) as i32;
        let iy = half + (ry * 0.03125) as i32;
        (0..=box_size_i)
            .contains(&ix)
            .then_some(())
            .and((0..=box_size_i).contains(&iy).then_some((ix, iy)))
    };

    let local_team = extras.local_team.unwrap_or_default();
    for (&number, player) in &hud.hud.players {
        let mate = player.team.eq_ignore_ascii_case(local_team);
        if number == extras.local_number || player.attrib & 1 != 0 || !mate {
            continue;
        }
        let pos = hud.hud.radar.get(&number).copied().unwrap_or_default();
        let Some((ix, iy)) = blip_xy(pos) else {
            continue;
        };
        let dz = pos.z - hud.origin.z;
        let red = radar_is_bomb_or_vip_blip(player.attrib, extras.local_team);
        let bit = u32::from(number).wrapping_sub(1);
        let tracked = extras.tracked_players.checked_shr(bit).unwrap_or(0) & 1 != 0;
        let (size, [r, g, b, a]) = radar_player_dot_style(red, tracked, dot_sz);
        draw_radar_dot(painter, ix, iy, dz, size, 0, r, g, b, a);
        let blink = hud.hud.player_blinks.get(&number);
        if blink.is_some_and(|blink| blink.step(hud.now, RADAR_BLINK_SECS)) {
            draw_radar_dot(painter, ix, iy, dz, size, 4, 230, 110, 25, 245);
        }
    }
    // The bomb on the ground is on the radar of Terrorists only.
    if local_team.eq_ignore_ascii_case("TERRORIST")
        && let Some((pos, planted)) = hud.hud.bomb
        && let Some((ix, iy)) = blip_xy(pos)
    {
        let (period, flags) = if planted {
            (RADAR_FAST_BLINK_SECS, 9)
        } else {
            (RADAR_SLOW_BLINK_SECS, 1)
        };
        if hud.hud.bomb_blink.step(hud.now, period) {
            let dz = pos.z - hud.origin.z;
            draw_radar_dot(painter, ix, iy, dz, dot_sz, flags, 250, 0, 0, 245);
        }
    }
    // Counter-Terrorists see the hostages; everybody sees where one was killed.
    for dot in hud.hud.hostages.values() {
        let shown = local_team.eq_ignore_ascii_case("CT") || dot.killed && dot.blink.is_running();
        let Some((ix, iy)) = blip_xy(dot.origin).filter(|_| shown) else {
            continue;
        };
        let (period, [r, g, b]) = if dot.killed {
            (RADAR_FAST_BLINK_SECS, [250, 25, 25])
        } else {
            (RADAR_SLOW_BLINK_SECS, [50, 50, 255])
        };
        if dot.blink.step(hud.now, period) {
            let dz = dot.origin.z - hud.origin.z;
            draw_radar_dot(painter, ix, iy, dz, dot_sz, 2, r, g, b, 245);
        }
    }
}

/// Where `CHudSniperScope::Draw` (`client.dll:0x10064f90`) puts the scope: the round part is 7/8 of
/// the screen height, everything else is black.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopeLayout {
    /// The square around the round part.
    pub round: Rect,
    /// Half of the gap that the cross lines leave around the centre.
    pub gap: f32,
}

pub fn scope_layout(screen: Rect) -> ScopeLayout {
    let (w, h) = (screen.width().floor(), screen.height().floor());
    let inset = (h / 16.0).floor();
    let left = inset + ((w - h) / 2.0).trunc();
    ScopeLayout {
        round: Rect::from_min_max(
            screen.min + Vec2::new(left, inset),
            screen.min + Vec2::new(w - left, h - inset),
        ),
        // `GetProportionalScaledValue(10)`: 480 lines are the base.
        gap: (h / 480.0 * 10.0).floor(),
    }
}

/// `CHudSniperScope::Draw`, then the `zoom` crosshair sprite of the weapon script
/// (`sniper_scope.spr`), which the engine draws over it: the inner cross, the mil dots and the red
/// centre dot.
fn draw_sniper_scope(
    painter: &egui::Painter,
    screen: Rect,
    sprites: Option<&HudSprites>,
    line: f32,
) {
    let ScopeLayout { round, gap } = scope_layout(screen);
    let black = Color32::BLACK;
    let center = Pos2::new(
        screen.left() + (screen.width() / 2.0).floor(),
        screen.top() + (screen.height() / 2.0).floor(),
    );

    if let Some([nw, ne, sw, se]) = sprites.and_then(|s| s.scope_arcs.as_ref()) {
        for (tex, a, b) in [
            (nw, round.min, center),
            (ne, round.right_top(), center),
            (sw, round.left_bottom(), center),
            (se, center, round.max),
        ] {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(tex.id(), Rect::from_two_pos(a, b), uv, Color32::WHITE);
        }
    } else {
        // No game files: a plain ring that covers the corners of the square.
        let half = round.height() * 0.5;
        let ring = half * 0.48;
        painter.circle_stroke(center, half + ring * 0.5, Stroke::new(ring, black));
    }

    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, black);
        }
    };
    let (l, t, r, b) = (screen.left(), screen.top(), screen.right(), screen.bottom());
    let Pos2 { x: cx, y: cy } = center;
    let x = cx - ((line - 1.0) * 0.5).floor();
    let y = cy + 1.0 - ((line - 1.0) * 0.5).floor();
    rect(x, t, x + line, cy - gap);
    rect(x, cy + gap, x + line, b);
    rect(l, y, cx - gap, y + line);
    rect(cx + gap, y, r, y + line);
    rect(l, t, r, round.top() + 1.0);
    rect(l, round.bottom() - 1.0, r, b);
    rect(l, round.top(), round.left() + 1.0, b);
    rect(round.right() - 1.0, round.top(), r, b);

    if let Some(sheet) = sprites.and_then(|s| s.sniper_scope_spr.as_ref()) {
        let [w, h] = sheet.size;
        paint_crosshair_sprite(painter, screen, sheet, [0.0, 0.0, w, h]);
    }
}

/// The crosshair of the engine (hw.dll `DrawCrosshair`): a part of a sprite in the middle of the
/// screen, not scaled.
fn paint_crosshair_sprite(
    painter: &egui::Painter,
    screen: Rect,
    sheet: &HudSheet,
    [x, y, w, h]: SpriteRect,
) {
    let half = |len: f32| (len / 2.0).floor();
    let center = screen.min + Vec2::new(half(screen.width()), half(screen.height()));
    let [tw, th] = sheet.size;
    let uv = |p: Pos2| {
        let at = |start: f32, len: f32, p: f32| start + 0.5 + (p - 0.5) * (len - 1.0) / len;
        Pos2::new(at(x, w, p.x) / tw, at(y, h, p.y) / th)
    };
    let quad = Rect::from_min_size(center - Vec2::new(half(w), half(h)), Vec2::new(w, h));
    paint_half_covered_quad(painter, sheet.tex.id(), quad, uv, Color32::WHITE);
}

/// The colour of a `TeamInfo` team name.
pub fn team_color(team: &str) -> Color32 {
    match team {
        "CT" => TEAM_CT_COLOR,
        "TERRORIST" => TEAM_T_COLOR,
        _ => AMBER,
    }
}

/// Alpha byte passed by `CVoiceStatusHud::UpdateSpeakerStatus` (`client.dll 0x100388d7: 0xb4`)
/// to `VoiceVGUILabel::SetBgColor(r, g, b, 180)`.
pub const VOICE_BG_ALPHA: u8 = 180;
/// Minimum vertical row pitch in `CVoiceStatusHud::RepositionLabels`
/// (`client.dll 0x1003849e..0x100384ac`: `cmp eax, 0x20; cmovl eax, ecx`).
pub const VOICE_LABEL_MIN_HEIGHT: f32 = 32.0;
/// Vertical spacing added between consecutive speaker plates
/// (`client.dll 0x100384eb`: `add ecx, 2`).
pub const VOICE_LABEL_GAP: f32 = 2.0;
/// Right margin of speaker plates (`client.dll 0x100384b9`: `ScreenWidth - wide - 8`).
pub const VOICE_LABEL_RIGHT_MARGIN: f32 = 8.0;
/// Right margin of the local microphone indicator
/// (`client.dll 0x10038727`: `ScreenWidth - icon_w - 10`).
pub const VOICE_LOCAL_RIGHT_MARGIN: f32 = 10.0;

/// Retail `CCStrikeVoiceStatusHelper::GetAckIconHeight` (`client.dll 0x10050270`):
/// `gHUD.m_iFontHeight * 3 + 6`, where `m_iFontHeight` is the height of `number_0` in
/// `sprites/hud.txt` (`25` -> `81` at `>= 640`, `16` -> `54` at `< 640`, `CHud::VidInit`
/// `0x100512db..0x10051473`, `cstrike/sprites/hud.txt:18,110`).
pub fn voice_ack_icon_height(screen_width: f32, hud_font_height: Option<f32>) -> f32 {
    let font_h = hud_font_height
        .filter(|h| *h > 0.0)
        .unwrap_or(if screen_width < 640.0 { 16.0 } else { 25.0 });
    font_h * 3.0 + 6.0
}

/// Retail `CVoiceStatusHud` remote speaker plate background color:
/// `CCStrikeVoiceStatusHelper::GetPlayerTextColor` (`client.dll 0x100501a0` + `0x100b1940`)
/// reads `ClientScheme.res` `"team0"` (`204,204,204`), `"team1"` (`255,64,64`), `"team2"`
/// (`153,204,255`) and `UpdateSpeakerStatus` (`0x100388d7`) applies alpha `180` (`0xb4`).
pub fn voice_team_bg_color(team: Option<&str>) -> Color32 {
    let rgb = match team {
        Some("CT") => TEAM_CT_COLOR,
        Some("TERRORIST") => TEAM_T_COLOR,
        _ => CHAT_SPEC_COLOR,
    };
    Color32::from_rgba_unmultiplied(rgb.r(), rgb.g(), rgb.b(), VOICE_BG_ALPHA)
}

/// Retail CS 1.6 `CVoiceStatusHud` voice indicators without VFS textures (fallback entry point).
pub fn draw_voice_speakers(
    ctx: &egui::Context,
    names: &BTreeMap<u8, String>,
    speakers: &[u8],
    local_talking: bool,
) {
    draw_voice_speakers_vgui(
        ctx,
        names,
        &BTreeMap::new(),
        speakers,
        local_talking,
        None,
        None,
        None,
    );
}

/// Convenience wrapper over [`draw_voice_speakers_retail`] for callers without a [`VguiRuntime`].
#[allow(clippy::too_many_arguments)]
pub fn draw_voice_speakers_vgui(
    ctx: &egui::Context,
    names: &BTreeMap<u8, String>,
    teams: &BTreeMap<u8, String>,
    speakers: &[u8],
    local_talking: bool,
    _local_team: Option<&str>,
    local_icon: Option<&TextureHandle>,
    speaker_icon: Option<&TextureHandle>,
) {
    draw_voice_speakers_retail(
        ctx,
        names,
        teams,
        speakers,
        local_talking,
        local_icon,
        speaker_icon,
        None,
        None,
        None,
    );
}

/// Retail CS 1.6 `CVoiceStatusHud` (`client.dll 0x10038410..0x10038910`, `0x10037d10..0x10037d5e`,
/// `0x100501a0..0x1005027f`):
/// - Remote speakers (`VoiceVGUILabel`): stacked downward from `ScreenHeight / 2`, right-aligned
///   at `ScreenWidth - wide - 8`, translucent team-colored fill (`alpha = 180`, no border),
///   untinted `gfx/vgui/speaker4.tga` (`16x16`) + `2px` pre-offset + white `ClientScheme`
///   `"Default"` text (`"%ls   "`), vertical step `max(content_h, 32) + 2`.
/// - Local transmit icon (`LocalPlayerIcon`): independent bottom-right anchor at
///   `(ScreenWidth - icon_w - 10, ScreenHeight - (m_iFontHeight * 3 + 6) - icon_h)` drawing
///   untinted `gfx/vgui/icntlk_pl.tga` (`32x32`).
#[allow(clippy::too_many_arguments)]
pub fn draw_voice_speakers_retail(
    ctx: &egui::Context,
    names: &BTreeMap<u8, String>,
    teams: &BTreeMap<u8, String>,
    speakers: &[u8],
    local_talking: bool,
    local_icon: Option<&TextureHandle>,
    speaker_icon: Option<&TextureHandle>,
    hud_font_height: Option<f32>,
    mut vgui_rt: Option<&mut VguiRuntime>,
    vfs: Option<&Vfs>,
) {
    if !local_talking && speakers.is_empty() {
        return;
    }
    let screen = ctx.content_rect();
    let screen_h = screen.height().round().max(480.0) as u32;
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("cs16_voice_speakers"),
    ));

    // Remote speaker plates: `CVoiceStatusHud::RepositionLabels` (`0x10038410`).
    let mut y = screen.top() + ((screen.height().round() as i32) / 2) as f32;
    for &slot in speakers {
        let base_label = names
            .get(&slot)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Player #{slot}"));
        // `CVoiceLabel::UpdateText` (`0x100cbf00`): `L"%ls   "` (three trailing spaces).
        let padded_text = format!("{base_label}   ");
        let bg = voice_team_bg_color(teams.get(&slot).map(String::as_str));

        let (icon_w, icon_h) = speaker_icon.map_or((0.0, 0.0), |t| {
            let [w, h] = t.size();
            (w as f32, h as f32)
        });
        let text_sz = if let Some(rt) = vgui_rt.as_deref_mut() {
            let client_fonts = rt.client_scheme.fonts.clone();
            rt.font_atlas.measure_text_scaled(
                ctx,
                vfs,
                &client_fonts,
                "client",
                "Default",
                screen_h,
                &padded_text,
                false,
            )
        } else {
            ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    padded_text.clone(),
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                )
                .size()
            })
        };

        // `VoiceVGUILabel::ApplySchemeSettings` (`0x10037d2f`): `SetImagePreOffset(1, 2)` and
        // VGUI2 `Label` horizontal text inset (`3px`).
        let pre_offset = if speaker_icon.is_some() { 2.0 } else { 0.0 };
        let text_inset_x = 3.0;
        let content_w = (text_inset_x + icon_w + pre_offset + text_sz.x + text_inset_x)
            .ceil()
            .max(32.0);
        let content_h = icon_h.max(text_sz.y).ceil().max(16.0);
        let step_h = content_h.max(VOICE_LABEL_MIN_HEIGHT);

        let x = (screen.right() - content_w - VOICE_LABEL_RIGHT_MARGIN).floor();
        let rect = Rect::from_min_size(Pos2::new(x, y.floor()), Vec2::new(content_w, content_h));
        painter.rect_filled(rect, egui::CornerRadius::ZERO, bg);

        let text_left = if let Some(tex) = speaker_icon {
            let icon_y = (rect.top() + (rect.height() - icon_h) * 0.5).floor();
            let icon_rect = Rect::from_min_size(
                Pos2::new(rect.left() + text_inset_x, icon_y),
                Vec2::new(icon_w, icon_h),
            );
            painter.image(
                tex.id(),
                icon_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            icon_rect.right() + pre_offset
        } else {
            rect.left() + text_inset_x
        };

        // `UpdateSpeakerStatus` (`0x100388b7`): `SetFgColor(255, 255, 255, 255)`.
        if let Some(rt) = vgui_rt.as_deref_mut() {
            let client_fonts = rt.client_scheme.fonts.clone();
            let text_rect = Rect::from_min_max(
                Pos2::new(text_left, rect.top()),
                Pos2::new(rect.right(), rect.bottom()),
            );
            rt.font_atlas.paint_text(
                &painter,
                ctx,
                vfs,
                &client_fonts,
                "client",
                "Default",
                screen_h,
                text_rect,
                &padded_text,
                Color32::WHITE,
                VguiTextDrawOpts {
                    align: TextAlignment::West,
                    process_hotkey: false,
                    proportional_scale: false,
                },
            );
        } else {
            painter.text(
                Pos2::new(text_left, rect.center().y.floor()),
                egui::Align2::LEFT_CENTER,
                &padded_text,
                egui::FontId::proportional(13.0),
                Color32::WHITE,
            );
        }

        y += step_h + VOICE_LABEL_GAP;
    }

    // Local microphone transmit indicator: `CVoiceStatusHud::UpdateSpeakerStatus` (`entindex == -2`,
    // `client.dll 0x100386e5..0x1003875f`).
    if local_talking {
        let ack_h = voice_ack_icon_height(screen.width(), hud_font_height);
        if let Some(tex) = local_icon {
            let [w, h] = tex.size();
            let icon_w = w as f32;
            let icon_h = h as f32;
            let icon_rect = Rect::from_min_size(
                Pos2::new(
                    (screen.right() - icon_w - VOICE_LOCAL_RIGHT_MARGIN).floor(),
                    (screen.bottom() - ack_h - icon_h).floor(),
                ),
                Vec2::new(icon_w, icon_h),
            );
            painter.image(
                tex.id(),
                icon_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            // Headless / asset-absent fallback at the exact retail `32x32` anchor (no ASCII tags).
            let icon_sz = 32.0;
            let icon_rect = Rect::from_min_size(
                Pos2::new(
                    (screen.right() - icon_sz - VOICE_LOCAL_RIGHT_MARGIN).floor(),
                    (screen.bottom() - ack_h - icon_sz).floor(),
                ),
                Vec2::new(icon_sz, icon_sz),
            );
            painter.rect_filled(
                icon_rect,
                egui::CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(255, 160, 0, VOICE_BG_ALPHA),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fade(flags: u16, duration: u16, hold: u16) -> ScreenFade {
        ScreenFade {
            duration,
            hold_time: hold,
            flags,
            color: [255, 255, 255, 200],
            started_at: 10.0,
        }
    }

    #[test]
    fn a_flash_holds_then_fades() {
        // FFADE_IN: the colour holds for one second, then fades out over two.
        let f = fade(0, 8192, 4096);
        assert_eq!(screen_fade_alpha(&f, 10.0), 200.0);
        assert_eq!(screen_fade_alpha(&f, 10.9), 200.0);
        assert!((screen_fade_alpha(&f, 12.0) - 100.0).abs() < 1.0);
        assert_eq!(screen_fade_alpha(&f, 14.0), 0.0);
    }

    #[test]
    fn a_fade_out_rises_and_can_stay() {
        let f = fade(1 | 4, 4096, 0);
        assert_eq!(screen_fade_alpha(&f, 10.0), 0.0);
        assert!((screen_fade_alpha(&f, 10.5) - 100.0).abs() < 1.0);
        assert_eq!(screen_fade_alpha(&f, 99.0), 200.0);
    }

    #[test]
    fn killfeed_names_map_to_hud_sprites() {
        assert_eq!(killfeed_sprite_name("ak47"), "d_ak47");
        assert_eq!(killfeed_sprite_name("mp5"), "d_mp5navy");
        assert_eq!(killfeed_sprite_name("grenade"), "d_grenade");
        assert_eq!(killfeed_sprite_name("hegrenade"), "d_grenade");
        assert_eq!(killfeed_sprite_name(""), "d_skull");
    }

    #[test]
    fn the_kill_feed_colours_names_by_the_number_of_the_team() {
        assert_eq!(killfeed_team_color(2), team_color("CT"));
        assert_eq!(killfeed_team_color(1), Color32::from_rgb(255, 63, 63));
        assert_eq!(killfeed_team_color(0), Color32::from_rgb(204, 204, 204));
    }

    #[test]
    fn intro_hidehud_shows_only_money() {
        let vis = compute_hud_visibility(
            false,
            0,
            HIDEHUD_WEAPONS | HIDEHUD_FLASHLIGHT | HIDEHUD_HEALTH | HIDEHUD_TIMER,
            true,
        );
        assert!(vis.money);
        assert!(!vis.health_armor);
        assert!(!vis.timer);
        assert!(!vis.ammo);
        assert!(!vis.weapon_buckets);
        assert!(!vis.radar);
        assert!(!vis.crosshair);
    }

    #[test]
    fn intro_without_hidehud_health_shows_money_and_radar() {
        let vis = compute_hud_visibility(false, 0, HIDEHUD_FLASHLIGHT, false);
        assert!(vis.money);
        assert!(!vis.health_armor);
        assert!(!vis.timer);
        assert!(!vis.ammo);
        assert!(!vis.weapon_buckets);
        assert!(vis.radar);
        assert!(!vis.crosshair);
    }

    #[test]
    fn chat_names_have_the_colour_of_the_team() {
        let ct = chat_team_color(Some("CT"));
        let t = chat_team_color(Some("TERRORIST"));
        let spec = chat_team_color(None);
        assert_eq!(ct, TEAM_CT_COLOR);
        assert_eq!(t, TEAM_T_COLOR);
        assert_eq!(spec, CHAT_SPEC_COLOR);
    }

    #[test]
    fn pickup_history_keeps_places_like_client_dll() {
        let mut hud = HudState::default();
        let mut history = PickupHistory::default();
        let weapon = |weapon_id| PickupKind::Weapon { weapon_id };
        let ammo = |amount| PickupKind::Ammo { ammo_id: 2, amount };
        let mut step = |new: Vec<PickupKind>, now: f64| {
            hud.pickups.extend(new);
            history.update(&mut hud, None, 800.0, now, now, 5.9);
            let kinds = history
                .slots()
                .iter()
                .map(|s| s.as_ref().map(|e| e.kind.clone()));
            let mut kinds: Vec<_> = kinds.collect();
            while kinds.last() == Some(&None) {
                kinds.pop();
            }
            kinds
        };
        // Message order; no card for ammo that was not taken; the same weapon twice is two cards.
        assert_eq!(
            step(vec![weapon(28), ammo(0), ammo(30), weapon(28)], 0.0),
            [Some(weapon(28)), Some(ammo(30)), Some(weapon(28))]
        );
        // Armour has no sprite: it takes a place and shows nothing.
        let armor = PickupKind::Item {
            classname: "item_kevlar".into(),
        };
        let all = step(vec![armor, weapon(16)], 3.0);
        assert_eq!(all[3..], [None, Some(weapon(16))]);
        // The first cards go after 5 whole seconds, the later one stays where it is.
        assert_eq!(
            step(vec![], 5.0),
            [None, None, None, None, Some(weapon(16))]
        );
        assert_eq!(step(vec![weapon(4)], 6.0)[5], Some(weapon(4)));
        // Only an empty history starts at the bottom again.
        assert!(step(vec![], 20.0).is_empty());
        assert_eq!(step(vec![weapon(4)], 21.0), [Some(weapon(4))]);
        // 800 lines have room for 11 cards; the 12th takes the first place.
        let full = step((1..=11).map(ammo).collect(), 22.0);
        assert_eq!((full.len(), &full[0]), (11, &Some(ammo(11))));
    }

    #[test]
    fn pickup_history_slot_y_and_alpha_match_client_dll() {
        assert_eq!(pickup_history_slot_y(800.0, 45.0, 0, 1.0), 638.0);
        assert_eq!(pickup_history_slot_y(800.0, 45.0, 1, 1.0), 588.0);
        assert_eq!(pickup_history_slot_y(800.0, 45.0, 2, 1.0), 538.0);
        assert_eq!(pickup_history_alpha(10.0, 10.0), None);
        assert_eq!(pickup_history_alpha(11.0, 10.0), None);
        assert_eq!(pickup_history_alpha(10.0, 15.0), Some(255));
        assert_eq!(pickup_history_alpha(14.0, 15.0), Some(80));
        assert_eq!(weapon_name_from_id(16), Some("weapon_usp"));
        assert_eq!(weapon_name_from_id(28), Some("weapon_ak47"));
    }

    #[test]
    fn scale_colors_and_additive_color_match_client_dll() {
        assert_eq!(scale_colors(AMBER, 100), [100, 62, 0]);
        assert_eq!(scale_colors(AMBER, 0), [0, 0, 0]);
        let add = hud_additive_color(AMBER, 100);
        assert_eq!(add.a(), 0);
        assert_eq!((add.r(), add.g(), add.b()), (100, 62, 0));
        assert_eq!(hud_additive_color(AMBER, 0), Color32::TRANSPARENT);
        assert_eq!(ammo_fade_alpha(200.0), 200);
        assert_eq!(ammo_fade_alpha(40.0), 100);
    }

    #[test]
    fn hud_numbers_keep_their_columns_like_draw_hud_number() {
        // 12 in a three-digit field: the hundreds column stays empty.
        let (cells, width) = hud_number_cells(12, DHN_DRAWZERO | DHN_3DIGITS);
        assert_eq!((cells, width), (vec![(1, 1), (2, 2)], 3));
        let (cells, width) = hud_number_cells(0, DHN_DRAWZERO | DHN_3DIGITS);
        assert_eq!((cells, width), (vec![(2, 0)], 3));
        let (cells, _) = hud_number_cells(5, DHN_2DIGITS | DHN_LEADING_ZERO);
        assert_eq!(cells, vec![(0, 0), (1, 5)]);
        assert_eq!(hud_number_cells(0, DHN_3DIGITS), (vec![], 0));
        // `%5i`: $800 starts in the third column, $16000 in the first.
        assert_eq!(account_number_cells(800), vec![(2, 8), (3, 0), (4, 0)]);
        assert_eq!(account_number_cells(16000)[0], (0, 1));
    }

    #[test]
    fn ammo_group_columns_match_the_1280_retail_capture() {
        // 640hud7 digits are 20 wide, the ammo icon 24. Retail draws the clip digits from x 1129
        // (the first of three columns is empty), the bar at 1166 and the reserve up to the icon.
        let with_clip = ammo_layout_x(1280.0, 20.0, 24.0, true);
        assert_eq!(with_clip.clip, Some((1096.0, 1166.0)));
        assert_eq!(with_clip.reserve_x, 1178.0);
        assert_eq!(ammo_layout_x(1280.0, 20.0, 24.0, false).reserve_x, 1176.0);
    }

    #[test]
    fn round_timer_hides_only_while_the_bomb_is_planted() {
        assert!(round_timer_shown(None), "a late joiner sees the timer");
        assert!(round_timer_shown(Some((Vec3::ZERO, false))));
        assert!(!round_timer_shown(Some((Vec3::ZERO, true))));
        assert_eq!(round_timer_seconds(289.97), 289);
        assert_eq!(round_timer_seconds(-3.0), 0);
    }

    #[test]
    fn sprite_quads_have_half_covered_borders() {
        // Retail puts the corners on pixel centres and draws with four samples: the first row and
        // column, and one more after the last, get half of the colour, the corners a quarter.
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let sheet = HudSheet {
            tex: ctx.load_texture(
                "quad_test",
                egui::ColorImage::example(),
                egui::TextureOptions::LINEAR,
            ),
            size: [8.0, 8.0],
            rgba: vec![255; 8 * 8 * 4],
            kind: TextureKind::Rgba,
        };
        let painter = ctx.layer_painter(egui::LayerId::background());
        paint_sprite_quad(
            &painter,
            &sheet,
            [2.0, 2.0, 4.0, 4.0],
            Pos2::new(10.0, 20.0),
            1.0,
            Color32::from_rgb(200, 100, 40),
        );
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let mesh = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("one mesh");
        assert_eq!(mesh.vertices.len(), 9 * 4);
        let reds: Vec<u8> = mesh.vertices.chunks(4).map(|c| c[0].color.r()).collect();
        assert_eq!(reds, [50, 100, 50, 100, 200, 100, 50, 100, 50]);
        assert!(mesh.vertices.iter().all(|v| v.color.a() == 0));
        assert_eq!(mesh.vertices[0].pos, Pos2::new(10.0, 20.0));
        let far = mesh.vertices.iter().fold(Pos2::ZERO, |a, v| a.max(v.pos));
        assert_eq!(far, Pos2::new(15.0, 25.0));
    }

    #[test]
    fn ammo_flashes_when_curweapon_would_be_sent() {
        let mut anim = HudAnimState::default();
        let mut hud = HudState {
            current_weapon_seq: 1,
            ..Default::default()
        };
        // Each picture shows the fade first and takes its own time off after that.
        anim.step(&hud, 0.0);
        assert_eq!(anim.ammo_fade, 200.0);
        anim.step(&hud, 0.25);
        assert_eq!(anim.ammo_fade, 200.0);
        hud.ammo.insert(1, 30); // `AmmoX` alone does not flash
        anim.step(&hud, 0.5);
        assert_eq!(anim.ammo_fade, 195.0);
        anim.step(&hud, 0.5);
        assert_eq!(anim.ammo_fade, 190.0);
        anim.step(&hud, 0.5);
        assert_eq!(anim.ammo_fade, 190.0, "the game stands still");
        hud.current_weapon_seq = 2; // the same weapon and clip again
        anim.step(&hud, 0.5);
        assert_eq!(anim.ammo_fade, 200.0);
    }

    #[test]
    fn gap_181_blink_acct_flashes_full_amber() {
        let normal = [255, 160, 0];
        // `client.dll:0x100438ac` stores 0xff, 0xa0, 0 and scales them by 0xff.
        let normal_red = [200, 10, 10];
        assert_eq!(money_main_color(3, normal, AMBER), [255, 160, 0]);
        assert_eq!(money_main_color(3, normal_red, AMBER), [255, 160, 0]);
        assert_eq!(money_main_color(2, normal_red, AMBER), normal_red);
        assert_eq!(money_main_color(2, normal, AMBER), normal);
        assert_eq!(money_main_color(0, normal, AMBER), normal);
    }

    #[test]
    fn gap_182_train_and_world_deaths_use_sprites() {
        assert_eq!(killfeed_sprite_name("func_tracktrain"), "d_tracktrain");
        assert_eq!(killfeed_sprite_name("tracktrain"), "d_tracktrain");
        assert_eq!(killfeed_sprite_name("train"), "d_tracktrain");
        assert_eq!(killfeed_sprite_name("world"), "d_skull");
    }

    #[test]
    fn gap_265_message_block_splits_lines_and_honours_shown_chars() {
        // Drive the real painter headless: a 2-line `#Cant_buy`-style message must emit one
        // text shape per line, stacked, and scan-out limits the visible chars.
        let ctx = egui::Context::default();
        let mut texts: Vec<(f32, String)> = Vec::new();
        let _ = crate::ui::vgui2::fallback_text::take_painted();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let message = ScreenText {
            fxtime: 0.0,
            ..hud_message::hint("#Cant_buy", 1.0)
        };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            let painter = ctx.layer_painter(egui::LayerId::background());
            let mut font_ctx: Option<HudFontCtx<'_>> = None;
            paint_hud_message(
                ctx,
                &painter,
                &mut font_ctx,
                "CreditsFont",
                screen,
                &message,
                "Line one\nLine two",
                0.105,
            );
        });
        out.textures_delta.clear();
        // The HUD fallback path draws hinted atlas glyphs; the test build records each run.
        for run in crate::ui::vgui2::fallback_text::take_painted() {
            texts.push((run.rect.min.y, run.text));
        }
        // 10 characters are out: the first line (8) and two of the second ("Li").
        assert!(texts.iter().any(|(_, t)| t == "Line one"), "{texts:?}");
        assert!(texts.iter().any(|(_, t)| t == "Li"), "{texts:?}");
        assert!(texts.iter().all(|(_, t)| t == "Line one" || t == "Li"));
        let y_of = |needle: &str| texts.iter().find(|(_, t)| t == needle).unwrap().0;
        assert!(y_of("Li") > y_of("Line one") && y_of("Line one") >= 560.0);
    }

    #[test]
    fn kill_feed_rows_follow_the_screen_height() {
        let mut state = HudState::default();
        for (slot, team) in [(1, "CT"), (2, "TERRORIST")] {
            let player = cs_clientcore::hud::PlayerScore {
                team: team.into(),
                ..Default::default()
            };
            state.players.insert(slot, player);
        }
        let notice = |killer, victim| DeathNotice {
            killer,
            victim,
            headshot: false,
            weapon: "ak47".into(),
            ..Default::default()
        };
        let feed = [notice(1, 2), notice(2, 1), notice(2, 2)];
        let names = [(0, "Ann".to_string()), (1, "Bob".to_string())].into();
        let owned = Default::default();
        let ctx = egui::Context::default();
        let rows = |height: f32, observer_mode: i32| {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, height));
            let _ = crate::ui::vgui2::fallback_text::take_painted();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let view = HudView {
                    hud: &state,
                    now: 0.0,
                    time_sec: 0.0,
                    names: &names,
                    owned: &owned,
                    feed: &feed,
                    chat: &[],
                    center: None,
                    weapon_switch_timer: 0.0,
                    alive: true,
                    suit: true,
                    scoped: false,
                    origin: Default::default(),
                    yaw_deg: 0.0,
                };
                let extras = HudExtrasContext {
                    observer_mode,
                    spectator_bars: observer_mode != 0,
                    ..Default::default()
                };
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                let ctx = ui.ctx();
                paint_death_notices(ctx, &painter, &mut None, None, &view, &extras, screen, 1.0);
            });
            out.textures_delta.clear();
            crate::ui::vgui2::fallback_text::take_painted()
                .into_iter()
                .map(|run| (run.text, run.rect.min.y, run.rect.max.x))
                .collect::<Vec<_>>()
        };
        let find = |rows: &[(String, f32, f32)], y: f32| {
            rows.iter()
                .filter(|r| r.1 == y)
                .map(|r| r.0.clone())
                .collect::<Vec<_>>()
        };
        let at_1080 = rows(1080.0, 0);
        assert_eq!(find(&at_1080, 72.0), ["Bob", "[ak47]", "Ann"]);
        assert_eq!(find(&at_1080, 108.0), ["Ann", "[ak47]", "Bob"]);
        // Nobody is named as the killer of a player who killed themself.
        assert_eq!(find(&at_1080, 144.0), ["Bob", "[ak47]"]);
        assert!(
            at_1080.iter().any(|r| r.0 == "Bob" && r.2 == 1893.0),
            "{at_1080:?}"
        );
        assert_eq!(find(&rows(480.0, 0), 48.0).len(), 3);
        // A spectator's feed starts under the top bar, which gets its height after the feed of the
        // first picture.
        assert_eq!(find(&rows(800.0, 4), 110.0).len(), 3);
        assert_eq!(find(&rows(800.0, 4), 106.0).len(), 3);
        assert_eq!(find(&rows(800.0, 0), 53.0).len(), 3);
        assert_eq!(find(&rows(800.0, 4), 106.0).len(), 3);
    }

    /// client.dll 0x1004dd80 and 0x10043690, and the retail team and class menus.
    #[test]
    fn clock_and_money_stand_higher_before_the_player_joins() {
        let state = HudState {
            round_time: 300,
            money: 800,
            ..HudState::default()
        };
        let names = [(0, "Ann".to_string())].into();
        let feed = [DeathNotice {
            killer: 1,
            victim: 1,
            ..Default::default()
        }];
        let owned = HashSet::new();
        let painted = |alive: bool, observer_mode: i32, scoreboard_open: bool| {
            let view = HudView {
                hud: &state,
                now: 11.0,
                time_sec: 11.0,
                names: &names,
                owned: &owned,
                feed: &feed,
                chat: &[],
                center: None,
                weapon_switch_timer: 0.0,
                alive,
                suit: alive,
                scoped: false,
                origin: Vec3::ZERO,
                yaw_deg: 0.0,
            };
            let extras = HudExtrasContext {
                hud_draw: true,
                observer_mode,
                spectator_bars: observer_mode != 0,
                scoreboard_open,
                ..HudExtrasContext::default()
            };
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            });
            let _ = crate::ui::vgui2::fallback_text::take_painted();
            let mut runtime = VguiRuntime::new();
            draw_cs16_hud_with_runtime(&ctx, None, &view, &extras, &mut runtime, None);
            ctx.end_pass().textures_delta.clear();
            let runs = crate::ui::vgui2::fallback_text::take_painted();
            let find = |text: &str| runs.iter().find(|r| r.text == text).map(|r| r.rect);
            assert!(find("Ann").is_some(), "the deaths also beside the scores");
            (
                find("4:49").map(|r| r.center().y.round()),
                find("$ 800").map(|r| r.min.y.round()),
            )
        };
        assert_eq!(painted(true, 0, false), (Some(776.0), Some(725.0)));
        assert_eq!(painted(false, 0, false), (Some(55.0), Some(675.0)));
        assert_eq!(painted(true, 0, true).0, None, "under the scoreboard");
        assert_eq!(painted(false, 4, false), (None, None), "a spectator");
    }

    /// client.dll 0x1004a0a0: only the hide flags, an open window and the suit decide.
    #[test]
    fn the_flashlight_icon_shows_unless_the_server_hides_it() {
        let names = BTreeMap::new();
        let owned = HashSet::new();
        let shapes = |hidden: u8, window_open: bool, alive: bool| {
            let state = HudState {
                hidden,
                ..HudState::default()
            };
            let view = HudView {
                hud: &state,
                now: 11.0,
                time_sec: 11.0,
                names: &names,
                owned: &owned,
                feed: &[],
                chat: &[],
                center: None,
                weapon_switch_timer: 0.0,
                alive,
                suit: alive,
                scoped: false,
                origin: Vec3::ZERO,
                yaw_deg: 0.0,
            };
            let extras = HudExtrasContext {
                hud_draw: true,
                window_open,
                ..HudExtrasContext::default()
            };
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            });
            draw_cs16_hud_with_extras(&ctx, None, &view, &extras);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            let corner = Rect::from_min_max(Pos2::new(1200.0, 0.0), Pos2::new(1280.0, 80.0));
            out.shapes
                .iter()
                .filter(
                    |s| matches!(&s.shape, egui::Shape::Rect(r) if corner.contains_rect(r.rect)),
                )
                .count()
        };
        assert_eq!(shapes(0, false, true), 1);
        assert_eq!(shapes(HIDEHUD_FLASHLIGHT, false, true), 0);
        assert_eq!(shapes(HIDEHUD_ALL, false, true), 0);
        assert_eq!(shapes(0, true, true), 0, "under a menu window");
        assert_eq!(shapes(0, false, false), 0, "no suit");
    }

    #[test]
    fn money_of_a_new_life_fades_in_as_a_gain() {
        let reset = cs_proto48::messages::SvcMessage::UserMsg {
            id: 1,
            name: "ResetHUD".into(),
            decoded: cs_proto48::usermsg::CsUserMsg::ResetHud,
        };
        let mut hud = HudState::default();
        let mut anim = HudAnimState::default();
        // The first picture of the program comes long after the time 0: nothing fades in.
        hud.set_money(800, false);
        anim.step(&hud, 11.0);
        assert_eq!(anim.money_fade, 0.0);
        hud.set_money(1100, true);
        anim.step(&hud, 11.5);
        assert_eq!((hud.money_change, anim.money_fade), (300, 4.5));
        anim.step(&hud, 16.5);
        assert_eq!(anim.money_fade, 0.0);
        // The next life starts with the same money.
        hud.handle(&reset, 17.0);
        hud.set_money(1100, false);
        anim.step(&hud, 17.0);
        assert_eq!((hud.money_change, anim.money_fade), (1100, 4.5));
        assert!(!hud.money_flash);
        // Without new money the new life starts with an amber 0.
        hud.set_money(1400, false);
        hud.handle(&reset, 17.1);
        anim.step(&hud, 17.1);
        assert_eq!((hud.money, anim.money_fade), (0, 0.0));
        // Another game goes on from the time of the last picture; an earlier time is no time.
        hud.set_money(800, false);
        anim.restart();
        anim.step(&hud, 2.0);
        assert_eq!(anim.money_fade, 5.0);
    }

    /// client.dll `0x1004fb90`, `0x1004dc20`, and the film of the original at 1280x800: columns 320
    /// to 959, rows 464 to 473.
    #[test]
    fn the_planting_bar_is_half_as_wide_as_the_picture() {
        let screen = |w, h| Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        assert_eq!(
            bar_place(screen(1280.0, 800.0)),
            (Pos2::new(320.0, 464.0), 640.0)
        );
        assert_eq!(
            bar_place(screen(1366.0, 767.0)),
            (Pos2::new(341.0, 447.0), 683.0)
        );

        let mut hud = HudState::default();
        let mut anim = HudAnimState::default();
        hud.bar = Some(BarState {
            duration: 3,
            start_percent: 0,
            started_at: 10.0,
        });
        anim.step(&hud, 10.04);
        anim.step(&hud, 10.09);
        let filled = |anim: &HudAnimState, now| bar_filled(anim.bar.unwrap(), now, 1280.0);
        assert_eq!(filled(&anim, 10.0), None, "before its first picture");
        assert_eq!(filled(&anim, 10.04), Some(0.0));
        assert_eq!(filled(&anim, 11.54), Some(318.0));
        assert_eq!(filled(&anim, 13.05), None);
        // With a kit half of the time is over.
        hud.bar = Some(BarState {
            duration: 10,
            start_percent: 50,
            started_at: 20.0,
        });
        anim.step(&hud, 20.0);
        assert_eq!(anim.bar, Some((15.0, 25.0)));
        assert_eq!(filled(&anim, 20.0), Some(318.0));
        hud.bar = None;
        anim.step(&hud, 21.0);
        assert_eq!(anim.bar, None);
    }

    /// client.dll `0x10065570`, `0x100659b0`: the first icon of a life starts in red, whenever it
    /// comes, and changes when a tenth of a second is over in `float`s. At 20 pictures a second
    /// the rounding makes that two or three pictures.
    #[test]
    fn a_flashing_icon_starts_red_with_the_life() {
        let mut hud = HudState::default();
        let mut anim = HudAnimState::default();
        let mut at = |hud: &HudState, picture: u32| {
            anim.step(hud, 1.0 + f64::from(picture) * 0.05);
            !anim.status_flash_red
        };
        for picture in 0..4 {
            assert!(at(&hud, picture), "no icon yet");
        }
        let icon = StatusIcon {
            status: 2,
            color: Some([0, 160, 0]),
        };
        hud.status_icons.set("c4", icon);
        let mut expected = Vec::new();
        let (mut lit, mut next) = (true, 0.0_f32);
        for picture in 4..60 {
            let now = (1.0 + f64::from(picture) * 0.05) as f32;
            if now > next {
                lit = !lit;
                next = (f64::from(now) + 0.1) as f32;
            }
            expected.push(lit);
        }
        assert!(!expected[0], "red");
        let runs: std::collections::BTreeSet<usize> =
            expected.chunk_by(|a, b| a == b).map(<[_]>::len).collect();
        assert!(runs.contains(&2) && runs.contains(&3), "{runs:?}");
        let shown: Vec<bool> = (4..60).map(|picture| at(&hud, picture)).collect();
        assert_eq!(shown, expected);
        // The icon goes, the flashing runs on; a new life starts over.
        hud.status_icons.remove("c4");
        let runs_on: Vec<bool> = (60..66).map(|picture| at(&hud, picture)).collect();
        assert!(runs_on.contains(&true) && runs_on.contains(&false));
        hud.hud_resets += 1;
        hud.status_icons = Default::default();
        assert!(at(&hud, 66) && at(&hud, 67));
    }

    #[test]
    fn blink_account_and_status_icon_flash_match_client_dll() {
        let mut hud = HudState {
            blink_account: 2,
            blink_account_seq: 1,
            ..HudState::default()
        };
        let mut anim = HudAnimState::default();
        anim.step(&hud, 1.0);
        assert_eq!(anim.money_blink_amt, 3);
        assert_eq!(anim.money_blink_amt & 1, 1);

        anim.step(&hud, 1.05);
        assert_eq!(anim.money_blink_amt, 3);
        anim.step(&hud, 1.16);
        assert_eq!(anim.money_blink_amt, 2);

        hud.blink_account = 1;
        hud.blink_account_seq = 2;
        anim.step(&hud, 1.20);
        assert_eq!(anim.money_blink_amt, 1);

        let c4 = StatusIcon {
            status: 2,
            color: Some([0, 160, 0]),
        };
        assert_eq!(
            status_color(&c4, true, AMBER),
            Some(Color32::from_rgb(0, 160, 0))
        );
        assert_eq!(
            status_color(&c4, false, AMBER),
            Some(Color32::from_rgb(250, 0, 0))
        );
        let hidden = StatusIcon {
            status: 0,
            color: Some([0, 160, 0]),
        };
        assert_eq!(status_color(&hidden, false, AMBER), None);
    }

    #[test]
    fn pain_fades_and_hazard_pulse_match_client_dll() {
        let mut hud = HudState {
            damage_seq: 1,
            damage: Some(cs_clientcore::hud::DamageState {
                armor: 0,
                health: 20,
                bits: crate::ui::hud_extras::DMG_BURN,
                origin: Vec3::new(20.0, 0.0, 0.0),
            }),
            ..HudState::default()
        };
        let mut anim = HudAnimState::default();
        anim.step_with_pose(&hud, 1.0, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [1.0, 1.0, 1.0, 1.0]);
        assert!(anim.hazard_expires.contains_key(&4)); // giDmgFlags[4] = BURN|SLOWBURN

        // Each picture draws the arrows first and takes twice its own time off after that.
        anim.step_with_pose(&hud, 1.0, Vec3::ZERO, Vec3::ZERO);
        anim.pain_fades = [1.0; 4];
        anim.step_with_pose(&hud, 1.25, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [1.0; 4]);
        anim.step_with_pose(&hud, 1.3125, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [0.5; 4]);
        anim.step_with_pose(&hud, 1.3125, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [0.375; 4]);
        anim.step_with_pose(&hud, 1.3125, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [0.0; 4]);

        // Directional threshold 0.3 at distance > 50 and zero origin clears all
        hud.damage_seq = 2;
        hud.damage = Some(cs_clientcore::hud::DamageState {
            armor: 0,
            health: 15,
            bits: 0,
            origin: Vec3::new(200.0, 0.0, 0.0),
        });
        anim.step_with_pose(&hud, 1.4, Vec3::ZERO, Vec3::ZERO);
        assert!(anim.pain_fades[0] > 0.99);
        assert_eq!(anim.pain_fades[1], 0.0);

        hud.damage_seq = 3;
        hud.damage = Some(cs_clientcore::hud::DamageState {
            armor: 0,
            health: 5,
            bits: 0,
            origin: Vec3::ZERO,
        });
        anim.step_with_pose(&hud, 1.5, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.pain_fades, [0.0, 0.0, 0.0, 0.0]);

        // The grenade at the player's feet is 53 units from the eye and 36 from the origin.
        let hit = |origin, angles| {
            let mut sides = [0.0; 4];
            let d = cs_clientcore::hud::DamageState {
                armor: 25,
                health: 48,
                bits: 0,
                origin,
            };
            damage_sides(&d, Vec3::new(0.0, 0.0, 36.0), angles, &mut sides);
            sides
        };
        assert_eq!(hit(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO), [1.0; 4]);
        // Further away the full view angles count: looking down, a hit from below is in front.
        let below = Vec3::new(0.0, 0.0, -64.0);
        assert_eq!(hit(below, Vec3::ZERO), [0.0; 4]);
        assert!(hit(below, Vec3::new(89.0, 0.0, 0.0))[0] > 0.99);

        // Hazard survives past 2.0 s while |sin(2t)|*256 >= 40, and clears in trough.
        let peak_t = 3.0 * std::f64::consts::FRAC_PI_4 + std::f64::consts::PI; // |sin(2t)| = 1.0
        anim.step_with_pose(&hud, peak_t, Vec3::ZERO, Vec3::ZERO);
        assert!(anim.hazard_expires.contains_key(&4));
        let trough_t = peak_t + std::f64::consts::FRAC_PI_4; // 2*t = 4*pi -> sin = 0
        anim.step_with_pose(&hud, trough_t, Vec3::ZERO, Vec3::ZERO);
        assert_eq!(anim.hazard_expires.len(), 1, "drawn once more");
        anim.step_with_pose(&hud, trough_t, Vec3::ZERO, Vec3::ZERO);
        assert!(anim.hazard_expires.is_empty());
    }

    #[test]
    fn scenario_flash_and_round_timer_panic_toggle() {
        let mut hud = HudState {
            scenario_seq: 1,
            scenario: Some(cs_clientcore::hud::ScenarioIcon {
                sprite: "c4".to_string(),
                alpha: 255,
                flash: Some((50, 0)),
            }),
            round_time: 10,
            round_time_at: 0.0,
            ..HudState::default()
        };
        let mut anim = HudAnimState::default();
        anim.step(&hud, 1.0);
        assert_eq!(anim.scenario_alpha, 255);
        assert!(anim.timer_panic_color);

        // Every picture takes a tenth off above 100. The first flash is due at once: the icon
        // came with the time of the picture before.
        anim.step(&hud, 1.1);
        assert_eq!(anim.scenario_alpha, 255);
        assert_eq!(anim.scenario_next_flash, 1.5);
        anim.step(&hud, 1.25);
        assert_eq!(anim.scenario_alpha, 229);
        assert!(!anim.timer_panic_color);
        anim.step(&hud, 1.25);
        assert_eq!(anim.scenario_alpha, 206);

        // The flash (50 * 0.01 = 0.5 s) shows in the picture after the one that is due.
        anim.step(&hud, 1.55);
        assert_eq!(anim.scenario_alpha, 185);
        anim.step(&hud, 1.55);
        assert_eq!(anim.scenario_alpha, 255);

        hud.scenario = None;
        hud.scenario_seq = 2;
        anim.step(&hud, 1.6);
        assert!(!anim.scenario_active);

        // A new `RoundTime` or `ResetHUD` makes the clock amber; above 30 seconds it keeps the
        // colour it has.
        anim.step(&hud, 1.7);
        assert!(anim.timer_panic_color);
        hud.round_time = 90;
        hud.round_time_at = 1.75;
        anim.step(&hud, 1.75);
        assert!(!anim.timer_panic_color);
        anim.timer_panic_color = true;
        anim.step(&hud, 1.8);
        assert!(anim.timer_panic_color);
        hud.hud_resets += 1;
        anim.step(&hud, 1.85);
        assert!(!anim.timer_panic_color);
    }

    #[test]
    fn health_visibility_layout_and_status_anchor_match_build_10210() {
        let shown = |suit, mode| {
            let v = compute_hud_visibility(suit, mode, 0, true);
            (v.health_armor, v.money, v.ammo, v.crosshair)
        };
        assert_eq!(shown(true, 0), (true, true, true, true));
        // Killed, watching the own body: the ammo stays until the client data loses the suit.
        assert_eq!(shown(true, 2), (false, false, true, true));
        assert_eq!(shown(false, 2), (false, false, false, false));
        assert_eq!(shown(false, 4), (false, false, false, true));

        let (cross_x, digits_x) = health_layout_x(24.0, 20.0);
        assert_eq!(cross_x, 12.0);
        assert_eq!(digits_x, 34.0);

        assert_eq!(status_icon_anchor_y(400.0, 1.0), 395.0);
        assert_eq!(status_icon_anchor_y(400.0, 0.5), 397.5);
    }

    #[test]
    fn deathnotice_expires_and_respects_zero_cvar() {
        let feed = vec![
            DeathNotice {
                killer: 1,
                victim: 2,
                headshot: false,
                weapon: "ak47".into(),
                ..Default::default()
            },
            DeathNotice {
                killer: 2,
                victim: 3,
                headshot: true,
                weapon: "usp".into(),
                ..Default::default()
            },
        ];
        let times = [1.0, 6.0];
        let active = filter_active_death_notices(&feed, Some(&times), 10.0, 6.0);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].weapon, "usp");
        assert!(filter_active_death_notices(&feed, Some(&times), 10.0, 0.0).is_empty());
    }

    /// What the whole HUD draws without its sprites: filled boxes, and where the rest is.
    fn boxes_and_rest(
        hud: &HudState,
        owned: &HashSet<u8>,
        buckets: Option<&WeaponMenu>,
    ) -> (Vec<(Rect, Color32)>, Vec<Rect>) {
        let names = BTreeMap::new();
        let view = HudView {
            hud,
            now: 1.0,
            time_sec: 0.0,
            names: &names,
            owned,
            feed: &[],
            chat: &[],
            center: None,
            weapon_switch_timer: 0.0,
            alive: true,
            suit: true,
            scoped: false,
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
        };
        let extras = HudExtrasContext {
            local_number: 1,
            radar_visible: true,
            hud_draw: true,
            buckets,
            ..HudExtrasContext::default()
        };
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        });
        draw_cs16_hud_impl(&ctx, None, &view, &extras, None);
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let (mut boxes, mut rest) = (Vec::new(), Vec::new());
        for s in &out.shapes {
            match &s.shape {
                egui::epaint::Shape::Rect(r) => boxes.push((r.rect, r.fill)),
                other => rest.push(other.visual_bounding_rect()),
            }
        }
        (boxes, rest)
    }

    #[test]
    fn health_and_radar_wait_for_the_first_health_message() {
        // client.dll 0x1004ff60: `Health` switches the element on that draws all of these.
        let mut hud = HudState::default();
        let owned = HashSet::new();
        // The number stands in the lower left corner, the radar in the upper left one.
        let corners = |hud: &HudState| {
            let (_, rest) = boxes_and_rest(hud, &owned, None);
            let within = |corner: Rect| rest.iter().any(|r| corner.contains(r.center()));
            [
                within(Rect::from_min_max(Pos2::ZERO, Pos2::new(130.0, 130.0))),
                within(Rect::from_min_max(
                    Pos2::new(0.0, 740.0),
                    Pos2::new(400.0, 800.0),
                )),
            ]
        };
        assert_eq!(corners(&hud), [false, false]);
        hud.health_told = true;
        assert_eq!(corners(&hud), [true, true]);
    }

    #[test]
    fn weapon_cards_start_right_under_the_number_tiles() {
        // client.dll 0x10044840: the first card stands at 10 plus the height of a tile (20 here).
        let mut hud = HudState::default();
        let usp = cs_clientcore::hud::WeaponInfo {
            name: "weapon_usp".into(),
            ammo1_type: 255,
            ammo1_max: 0,
            ammo2_type: 255,
            ammo2_max: 0,
            slot: 1,
            position: 4,
            weapon_id: 16,
            flags: 0,
        };
        hud.weapons.insert(16, usp);
        let owned = HashSet::from([16, 31]);
        let mut menu = WeaponMenu::default();
        menu.on_slot(&hud, 1 << 16 | 1 << 31, 2, 0.0);
        assert_eq!(menu.selected(), Some(16));
        let (closed, _) = boxes_and_rest(&hud, &owned, None);
        let (open, _) = boxes_and_rest(&hud, &owned, Some(&menu));
        let new: Vec<_> = open.iter().filter(|b| !closed.contains(b)).collect();
        assert_eq!(new.len(), 1, "{new:?}");
        assert_eq!(new[0].0.top(), 30.0);
    }

    fn radar_fill_colors(hud: &HudState, local_team: &str, now: f64) -> Vec<Color32> {
        let names = BTreeMap::new();
        let owned = HashSet::new();
        let view = HudView {
            hud,
            now,
            time_sec: 0.0,
            names: &names,
            owned: &owned,
            feed: &[],
            chat: &[],
            center: None,
            weapon_switch_timer: 0.0,
            alive: true,
            suit: true,
            scoped: false,
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
        };
        let extras = HudExtrasContext {
            local_team: Some(local_team),
            local_number: 1,
            tracked_players: 1 << 5,
            ..HudExtrasContext::default()
        };
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        });
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("gap179_radar"),
        ));
        draw_radar_with_extras(&painter, None, &view, &extras, 1.0);
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Rect(r) => Some(r.fill),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn gap_179_radar_paints_violet_teammates_red_carriers_and_hides_the_dead_and_enemies() {
        use cs_clientcore::hud::PlayerScore;
        let violet = fill_additive_color(Color32::from_rgb(150, 75, 250), 235);
        let red = fill_additive_color(Color32::from_rgb(250, 0, 0), 235);
        let player = |team: &str, attrib: u8| PlayerScore {
            team: team.to_string(),
            attrib,
            ..Default::default()
        };
        let mut hud = HudState::default();
        // T team: a plain teammate, the bomb carrier, a dead teammate; plus a CT enemy.
        hud.players.insert(1, player("TERRORIST", 0));
        hud.players.insert(2, player("TERRORIST", 0));
        hud.players.insert(3, player("TERRORIST", 2));
        hud.players.insert(4, player("TERRORIST", 1));
        hud.players.insert(5, player("CT", 0));
        for (slot, x) in [(2u8, 100.0), (3, 200.0), (4, 300.0), (5, 400.0)] {
            hud.radar.insert(slot, Vec3::new(x, 0.0, 0.0));
        }
        let t_view = radar_fill_colors(&hud, "TERRORIST", 100.0);
        assert_eq!(
            t_view.iter().filter(|c| **c == violet).count(),
            1,
            "one live teammate"
        );
        assert_eq!(
            t_view.iter().filter(|c| **c == red).count(),
            1,
            "bomb carrier is red"
        );

        // The CT viewer never sees the T bomb carrier or T players (not on the same team).
        let ct_view = radar_fill_colors(&hud, "CT", 100.0);
        assert_eq!(ct_view.iter().filter(|c| **c == red).count(), 0);
        assert_eq!(
            ct_view.iter().filter(|c| **c == violet).count(),
            1,
            "only the CT mate"
        );

        // A mate marked with `trackplayer` is red.
        hud.players.insert(6, player("CT", 0));
        let marked = fill_additive_color(Color32::from_rgb(185, 20, 20), 235);
        assert!(radar_fill_colors(&hud, "CT", 100.0).contains(&marked));
    }

    #[test]
    fn the_bomb_and_hostages_blink_on_the_radar_of_the_team_they_matter_to() {
        use cs_proto48::usermsg::CsUserMsg;
        let color = |r, g, b| fill_additive_color(Color32::from_rgb(r, g, b), 245);
        let (bomb, alive, killed) = (color(250, 0, 0), color(50, 50, 255), color(250, 25, 25));
        let mut hud = HudState::default();
        let send = |hud: &mut HudState, name: &str, msg| {
            let msg = cs_proto48::messages::SvcMessage::UserMsg {
                id: 70,
                name: name.into(),
                decoded: msg,
            };
            hud.handle(&msg, 0.0);
        };
        let origin = Vec3::new(50.0, 0.0, 0.0);
        let dropped = CsUserMsg::BombDrop {
            origin,
            planted: false,
        };
        let hostage = CsUserMsg::HostagePos {
            flag: 1,
            hostage_id: 1,
            origin,
        };
        send(&mut hud, "BombDrop", dropped);
        send(&mut hud, "HostagePos", hostage);
        // Dark at first, lit after 0.35 s, dark again after 0.7 s.
        let shown =
            |hud: &HudState, team, now, dot| radar_fill_colors(hud, team, now).contains(&dot);
        let pictures = [
            (1.0, false),
            (1.3, false),
            (1.36, true),
            (1.7, true),
            (1.72, false),
        ];
        for (now, lit) in pictures {
            assert_eq!(shown(&hud, "TERRORIST", now, bomb), lit, "{now}");
            assert_eq!(shown(&hud, "CT", now, alive), lit, "{now}");
        }
        assert!(!shown(&hud, "CT", 2.1, bomb));
        assert!(!shown(&hud, "TERRORIST", 2.1, alive));
        // Where one was killed blinks for everybody, every 0.15 s and 15 times.
        send(&mut hud, "HostageK", CsUserMsg::HostageK(1));
        let lit = (0..40).filter(|i| shown(&hud, "TERRORIST", 3.0 + 0.151 * f64::from(*i), killed));
        assert_eq!(lit.count(), 7);
    }

    #[test]
    fn the_radar_needs_no_suit_but_goes_with_the_dead_mark() {
        use cs_clientcore::hud::PlayerScore;
        let (names, owned) = (BTreeMap::new(), HashSet::new());
        let radar = |suit: bool, attrib: u8, observer_mode: i32| {
            let mut state = HudState {
                health_told: true,
                ..HudState::default()
            };
            let me = PlayerScore {
                attrib,
                ..Default::default()
            };
            state.players.insert(1, me);
            let view = HudView {
                hud: &state,
                now: 11.0,
                time_sec: 11.0,
                names: &names,
                owned: &owned,
                feed: &[],
                chat: &[],
                center: None,
                weapon_switch_timer: 0.0,
                alive: true,
                suit,
                scoped: false,
                origin: Vec3::ZERO,
                yaw_deg: 0.0,
            };
            let extras = HudExtrasContext {
                hud_draw: true,
                local_number: 1,
                observer_mode,
                ..HudExtrasContext::default()
            };
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            });
            draw_cs16_hud_with_extras(&ctx, None, &view, &extras);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            out.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Circle(c) if c.center == Pos2::new(64.0, 64.0)),
            )
        };
        assert!(radar(true, 0, 0));
        assert!(radar(false, 0, 0), "the picture before the new life");
        assert!(!radar(true, 1, 0), "marked dead");
        assert!(!radar(true, 0, 3), "watching");
    }

    #[test]
    fn gap_179_hideradar_stops_the_radar_and_drawradar_restores_it() {
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        let mut extras = HudExtrasContext::default();
        extras.apply_cvars(&cvars);
        assert!(extras.radar_visible);
        cvars.execute_script("hideradar");
        extras.apply_cvars(&cvars);
        assert!(!extras.radar_visible);
        cvars.execute_script("drawradar");
        extras.apply_cvars(&cvars);
        assert!(extras.radar_visible);
    }

    #[test]
    fn gap_219_nvg_overlay_is_one_green_fill_with_the_nvgadjust_alpha() {
        let nvg_fill = |extras: &HudExtrasContext<'_>| -> Vec<Color32> {
            let hud = HudState {
                night_vision: true,
                ..HudState::default()
            };
            let names = BTreeMap::new();
            let owned = HashSet::new();
            let view = HudView {
                hud: &hud,
                now: 1.0,
                time_sec: 1.0,
                names: &names,
                owned: &owned,
                feed: &[],
                chat: &[],
                center: None,
                weapon_switch_timer: 0.0,
                alive: true,
                suit: true,
                scoped: false,
                origin: Vec3::ZERO,
                yaw_deg: 0.0,
            };
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            });
            draw_cs16_hud_with_runtime(
                &ctx,
                None,
                &view,
                extras,
                &mut crate::ui::vgui2::VguiRuntime::new(),
                None,
            );
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Rect(r) if r.rect == screen => Some(r.fill),
                    _ => None,
                })
                .collect()
        };
        let mut extras = HudExtrasContext::default();
        assert_eq!(
            nvg_fill(&extras),
            vec![Color32::from_rgb_additive(22, 97, 22)]
        );
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        for _ in 0..3 {
            cvars.execute_script("+nvgadjust");
        }
        extras.apply_cvars(&cvars);
        assert_eq!(
            nvg_fill(&extras),
            vec![Color32::from_rgb_additive(27, 124, 27)]
        );
    }

    #[test]
    fn gap_179_bomb_blip_is_red_for_t_and_vip_blip_red_for_ct_only() {
        assert!(radar_is_bomb_or_vip_blip(2, Some("TERRORIST")));
        assert!(!radar_is_bomb_or_vip_blip(2, Some("CT")));
        assert!(radar_is_bomb_or_vip_blip(4, Some("CT")));
        assert!(!radar_is_bomb_or_vip_blip(4, Some("TERRORIST")));
        assert!(radar_is_bomb_or_vip_blip(2, None) && radar_is_bomb_or_vip_blip(4, None));
        assert!(!radar_is_bomb_or_vip_blip(0, Some("CT")));
    }

    #[test]
    fn centerprint_and_radar_vip_dot_match_build_10210() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let (pos, col) = center_print_layout(screen);
        assert_eq!(pos, Pos2::new(640.0, 280.0));
        assert_eq!(col, Color32::from_rgb(255, 180, 30));

        let style = |red, tracked| radar_player_dot_style(red, tracked, 2);
        assert_eq!(style(true, true), (2, [250, 0, 0, 235]));
        assert_eq!(style(false, false), (2, [150, 75, 250, 235]));
        assert_eq!(style(false, true), (4, [185, 20, 20, 235]));

        // World/fall deaths map to `d_skull`, never `[world]`.
        assert_eq!(killfeed_sprite_name("world"), "d_skull");
        assert_eq!(killfeed_sprite_name("worldspawn"), "d_skull");
        assert_eq!(killfeed_sprite_name("trigger_hurt"), "d_skull");
    }

    #[test]
    fn the_free_look_has_the_crosshair_of_the_observer() {
        let ctx = egui::Context::default();
        let sheet = hud_color_hud_tests::flat_sprite(64, 1);
        let vfs = Vfs::from_memory([
            (
                "sprites/observer.txt".to_string(),
                b"2\ncrosshair 320 other 0 0 8 8\ncrosshair 640 marks 24 0 24 25\n".to_vec(),
            ),
            ("sprites/marks.spr".to_string(), sheet),
        ]);
        let sprites = HudSprites::load(&ctx, &vfs);
        let texture = sprites.observer_crosshair.as_ref().unwrap().0.tex.id();
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        // Where the sprite is drawn, if it is.
        let place = |crosshair, cvars: &cs_cvar::CVarRegistry| {
            let hud = HudState {
                crosshair,
                ..HudState::default()
            };
            let view = HudView {
                hud: &hud,
                now: 1.0,
                time_sec: 1.0,
                names: &BTreeMap::new(),
                owned: &std::collections::HashSet::new(),
                feed: &[],
                chat: &[],
                center: None,
                weapon_switch_timer: 0.0,
                alive: false,
                suit: false,
                scoped: false,
                origin: Vec3::ZERO,
                yaw_deg: 0.0,
            };
            let mut extras = HudExtrasContext {
                observer_mode: 3,
                ..HudExtrasContext::default()
            };
            extras.apply_cvars(cvars);
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            });
            draw_cs16_hud_with_extras(&ctx, Some(&sprites), &view, &extras);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            out.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture => Some(mesh.calc_bounds()),
                _ => None,
            })
        };
        // The half covered row and column after the last one belong to it.
        let middle = Rect::from_min_size(Pos2::new(628.0, 388.0), Vec2::new(25.0, 26.0));
        assert_eq!(place(1, &cvars), Some(middle));
        assert_eq!(place(0, &cvars), None);
        for cvar in ["cl_observercrosshair", "crosshair"] {
            cvars.set(cvar, "0");
            assert_eq!(place(1, &cvars), None, "{cvar}");
            cvars.set(cvar, "1");
        }
        assert!(place(1, &cvars).is_some());
    }

    #[test]
    fn sniper_scope_loads_from_vfs_and_draws_the_zoom_sprite() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut sprites: Option<HudSprites> = None;

        if let Some(root) = std::env::var_os("CS16_GAMEDIR")
            && let Ok(vfs) = cs_vfs::Vfs::discover(
                Some(std::path::Path::new(&root)),
                cs_vfs::VfsConfig::default(),
            )
        {
            let spr = load_sniper_scope_sprite(&vfs).expect("sniper_scope.spr loads from VFS");
            assert!(!spr.frames.is_empty());
            assert_eq!(spr.tex_format, SpriteTexFormat::AlphaTest);
            let loaded = HudSprites::load(&ctx, &vfs);
            assert!(
                loaded.has_scope_arcs(),
                "scope_arc*.tga must load in HudSprites"
            );
            assert!(
                loaded.has_sniper_scope_sprite(),
                "sniper_scope.spr must load in HudSprites"
            );
            let (sheet, place) = loaded.observer_crosshair.as_ref().expect("observer.txt");
            assert_eq!(sheet.size, [128.0, 128.0]);
            assert_eq!(*place, [24.0, 0.0, 24.0, 24.0]);
            sprites = Some(loaded);
        } else {
            eprintln!("SKIPPED retail sniper_scope.spr VFS check: CS16_GAMEDIR not available");
        }

        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        ctx.begin_pass(input);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("test_sniper_scope"),
        ));
        draw_sniper_scope(&painter, screen, sprites.as_ref(), 1.0);
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        // Four lines and four borders; with the game files four arcs and the mil-dot sprite,
        // without them a ring.
        assert_eq!(out.shapes.len(), if sprites.is_some() { 13 } else { 9 });
    }

    #[test]
    fn the_lines_of_the_scope_get_as_thick_as_asked() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        for (custom, value, width) in [
            ("0", "4", 1.0),
            ("1", "1", 1.0),
            ("1", "4", 4.0),
            ("1", "99", 20.0),
            ("1", "0", 0.0),
        ] {
            cvars.set("cl_crosshair_custom", custom);
            cvars.set("cl_crosshair_sniper_width", value);
            let mut extras = HudExtrasContext::default();
            extras.apply_cvars(&cvars);
            let ctx = egui::Context::default();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            });
            let painter = ctx.debug_painter();
            draw_sniper_scope(&painter, screen, None, extras.scope_line);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            let above = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.min.y == 0.0 && r.rect.width() < 30.0 => {
                    Some(r.rect)
                }
                _ => None,
            });
            assert_eq!(above.map_or(0.0, |r| r.width()), width);
            if width == 1.0 {
                assert_eq!(above.map(|r| r.min.x), Some(640.0));
            }
        }
    }

    #[test]
    fn scope_is_seven_eighths_of_the_height() {
        // Measured in the retail captures at 1280x800: black up to y 50, circle 291..988, lines
        // cut 16 pixels before the centre.
        let l = scope_layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        assert_eq!(l.round.min, Pos2::new(290.0, 50.0));
        assert_eq!(l.round.max, Pos2::new(990.0, 750.0));
        assert_eq!(l.gap, 16.0);
        let l = scope_layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)));
        assert_eq!(l.round.min, Pos2::new(487.0, 67.0));
        assert_eq!(l.gap, 22.0);
    }

    #[test]
    fn gap_252_hud_sprites_loads_all_hud_txt_and_custom_weapon_sheets_dynamically() {
        fn minimal_spr_v2() -> Vec<u8> {
            let mut b = Vec::new();
            b.extend_from_slice(b"IDSP");
            b.extend_from_slice(&2i32.to_le_bytes()); // version 2
            b.extend_from_slice(&0i32.to_le_bytes()); // type
            b.extend_from_slice(&0i32.to_le_bytes()); // tex_format (Normal)
            b.extend_from_slice(&1.0f32.to_le_bytes()); // bounding radius
            b.extend_from_slice(&4i32.to_le_bytes()); // max width
            b.extend_from_slice(&4i32.to_le_bytes()); // max height
            b.extend_from_slice(&1i32.to_le_bytes()); // num frames
            b.extend_from_slice(&0.0f32.to_le_bytes()); // beam length
            b.extend_from_slice(&0i32.to_le_bytes()); // sync type
            b.extend_from_slice(&256u16.to_le_bytes()); // palette size
            for i in 0..256u16 {
                b.extend_from_slice(&[i as u8, i as u8, i as u8]);
            }
            b.extend_from_slice(&0i32.to_le_bytes()); // single frame
            b.extend_from_slice(&0i32.to_le_bytes()); // origin_x
            b.extend_from_slice(&0i32.to_le_bytes()); // origin_y
            b.extend_from_slice(&4i32.to_le_bytes()); // width
            b.extend_from_slice(&4i32.to_le_bytes()); // height
            b.extend_from_slice(&[200u8; 16]); // 4x4 pixels
            b
        }

        let spr = minimal_spr_v2();
        let vfs = Vfs::from_memory([
            (
                "sprites/hud.txt".to_string(),
                b"3\nautoaim_c 640 crosshairs 0 0 4 4\ntrain_back 320 320hud3 0 0 4 4\ndmg_bio 320 320hud4 0 0 4 4\n"
                    .to_vec(),
            ),
            (
                "sprites/weapon_custommod.txt".to_string(),
                b"2\nweapon 640 640hud99 0 0 4 4\nweapon_s 640 640hud99 0 0 4 4\n".to_vec(),
            ),
            ("sprites/crosshairs.spr".to_string(), spr.clone()),
            ("sprites/320hud3.spr".to_string(), spr.clone()),
            ("sprites/320hud4.spr".to_string(), spr.clone()),
            ("sprites/640hud99.spr".to_string(), spr),
        ]);

        let ctx = egui::Context::default();
        let loaded = HudSprites::load(&ctx, &vfs);
        assert!(loaded.has_sheet("crosshairs"));
        assert!(loaded.has_sheet("320hud3"));
        assert!(loaded.has_sheet("320hud4"));
        assert!(loaded.has_sheet("640hud99"));
        assert!(loaded.has_selected_weapon_card("weapon_custommod"));
    }

    #[test]
    fn gap_252_retail_hud_sprites_loads_crosshairs_and_320hud3_4() {
        let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but retail game assets were not found"
            );
            eprintln!("SKIPPED: retail game assets not found (set CS16_GAMEDIR)");
            return;
        };
        let ctx = egui::Context::default();
        let loaded = HudSprites::load(&ctx, &vfs);
        assert!(
            loaded.has_sheet("crosshairs"),
            "crosshairs.spr from hud.txt"
        );
        assert!(loaded.has_sheet("320hud3"), "320hud3.spr from hud.txt");
        assert!(loaded.has_sheet("320hud4"), "320hud4.spr from hud.txt");
        for entry in load_hud_txt(&vfs).expect("retail hud.txt parses") {
            let spr_path = format!("sprites/{}.spr", entry.sprite_name);
            if vfs.exists(&spr_path) {
                assert!(
                    loaded.has_sheet(&entry.sprite_name),
                    "sheet {} referenced by hud.txt must be loaded",
                    entry.sprite_name
                );
            }
        }
    }

    #[test]
    fn gap_188_voice_plates_match_client_dll_layout_colors_and_untinted_icons() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
        let pl_img = egui::ColorImage::filled([32, 32], Color32::WHITE);
        let spk_img = egui::ColorImage::filled([16, 16], Color32::WHITE);
        let pl_tex = ctx.load_texture("test_icntlk_pl", pl_img, egui::TextureOptions::NEAREST);
        let spk_tex = ctx.load_texture("test_speaker4", spk_img, egui::TextureOptions::NEAREST);

        let mut names = BTreeMap::new();
        names.insert(1u8, "Alpha".to_string());
        names.insert(2u8, "Bravo".to_string());
        names.insert(3u8, "Spec".to_string());
        let mut teams = BTreeMap::new();
        teams.insert(1u8, "CT".to_string());
        teams.insert(2u8, "TERRORIST".to_string());
        teams.insert(3u8, "SPECTATOR".to_string());

        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        draw_voice_speakers_retail(
            &ctx,
            &names,
            &teams,
            &[1, 2, 3],
            true,
            Some(&pl_tex),
            Some(&spk_tex),
            Some(25.0),
            None,
            None,
        );
        let mut out = ctx.end_pass();
        out.textures_delta.clear();

        let mut plate_rects: Vec<(Rect, Color32)> = Vec::new();
        let mut local_icon_rect: Option<Rect> = None;
        let mut speaker_icon_rects: Vec<Rect> = Vec::new();
        let mut texts: Vec<(String, Color32)> = Vec::new();

        for clipped in &out.shapes {
            match &clipped.shape {
                egui::epaint::Shape::Rect(r) => {
                    assert_eq!(
                        r.stroke,
                        Stroke::NONE,
                        "retail VoiceVGUILabel has no border stroke"
                    );
                    plate_rects.push((r.rect, r.fill));
                }
                egui::epaint::Shape::Mesh(m) => {
                    assert!(
                        m.vertices.iter().all(|v| v.color == Color32::WHITE),
                        "retail icntlk_pl / speaker4 icons must be drawn untinted (WHITE)"
                    );
                    let bounds = m.calc_bounds();
                    if m.texture_id == pl_tex.id() {
                        local_icon_rect = Some(bounds);
                    } else if m.texture_id == spk_tex.id() {
                        speaker_icon_rects.push(bounds);
                    }
                }
                egui::epaint::Shape::Text(t) => {
                    let s = t.galley.text().to_string();
                    assert!(!s.contains("[MIC]"), "must not draw ASCII [MIC]: {s}");
                    assert!(!s.contains("[VOICE]"), "must not draw ASCII [VOICE]: {s}");
                    let col = t
                        .galley
                        .job
                        .sections
                        .first()
                        .map(|sec| sec.format.color)
                        .unwrap_or(t.override_text_color.unwrap_or(Color32::TRANSPARENT));
                    texts.push((s, col));
                }
                _ => {}
            }
        }

        // Retail `CVoiceStatusHud::RepositionLabels` (`client.dll 0x10038410..0x10038506`):
        // 3 plates stacked downward from ScreenHeight/2 = 384, right-aligned at 1024 - 8 = 1016,
        // vertical pitch max(tall, 32) + 2 = 34, team bg alpha 180 (`0xb4`).
        assert_eq!(plate_rects.len(), 3);
        assert_eq!(plate_rects[0].0.top(), 384.0);
        assert_eq!(plate_rects[1].0.top(), 384.0 + 34.0);
        assert_eq!(plate_rects[2].0.top(), 384.0 + 68.0);
        for (rect, _) in &plate_rects {
            assert_eq!(rect.right(), 1024.0 - 8.0);
        }
        assert_eq!(plate_rects[0].1, voice_team_bg_color(Some("CT")));
        assert_eq!(plate_rects[1].1, voice_team_bg_color(Some("TERRORIST")));
        assert_eq!(plate_rects[2].1, voice_team_bg_color(Some("SPECTATOR")));
        assert_eq!(
            plate_rects[0].1,
            Color32::from_rgba_unmultiplied(153, 204, 255, 180)
        );
        assert_eq!(
            plate_rects[1].1,
            Color32::from_rgba_unmultiplied(255, 64, 64, 180)
        );
        assert_eq!(
            plate_rects[2].1,
            Color32::from_rgba_unmultiplied(204, 204, 204, 180)
        );

        // Untinted 16x16 speaker4 icons + white text with 3 trailing spaces (`0x100cbf00`).
        assert_eq!(speaker_icon_rects.len(), 3);
        for r in &speaker_icon_rects {
            assert_eq!(r.size(), Vec2::new(16.0, 16.0));
        }
        assert_eq!(texts.len(), 3);
        assert_eq!(texts[0], ("Alpha   ".to_string(), Color32::WHITE));
        assert_eq!(texts[1], ("Bravo   ".to_string(), Color32::WHITE));
        assert_eq!(texts[2], ("Spec   ".to_string(), Color32::WHITE));

        // Retail `LocalPlayerIcon` (`0x1003871e..0x10038743`, `GetAckIconHeight` `0x10050270`):
        // x = 1024 - 32 - 10 = 982, y = 768 - (25 * 3 + 6) - 32 = 655.
        let local_r = local_icon_rect.expect("local talking must draw icntlk_pl texture");
        assert_eq!(local_r.min, Pos2::new(982.0, 655.0));
        assert_eq!(local_r.size(), Vec2::new(32.0, 32.0));
        assert_eq!(voice_ack_icon_height(640.0, None), 81.0);
        assert_eq!(voice_ack_icon_height(320.0, None), 54.0);
    }

    #[test]
    fn gap_188_retail_vgui_asset_bank_loads_icntlk_pl_and_speaker4_tga() {
        let Ok(vfs) = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            assert!(
                std::env::var("CS16_REQUIRE_RETAIL").as_deref() != Ok("1"),
                "CS16_REQUIRE_RETAIL=1 but retail game assets were not found"
            );
            eprintln!("SKIPPED: retail game assets not found (set CS16_GAMEDIR)");
            return;
        };
        let ctx = egui::Context::default();
        let bank = crate::ui::vgui_assets::VguiAssetBank::load(&ctx, Some(&vfs));
        let local = bank
            .voice_local_icon
            .as_ref()
            .expect("retail VFS must load gfx/vgui/icntlk_pl.tga");
        assert_eq!(local.size(), [32, 32], "retail icntlk_pl.tga is 32x32");
        let speaker = bank
            .voice_speaker_icon
            .as_ref()
            .expect("retail VFS must load gfx/vgui/speaker4.tga");
        assert_eq!(speaker.size(), [16, 16], "retail speaker4.tga is 16x16");

        // Retail `cstrike/sprites/hud.txt` `number_0` heights: `16` at `<640` (`16*3+6=54`),
        // `25` at `>=640` (`25*3+6=81`).
        let sprites = HudSprites::load(&ctx, &vfs);
        assert_eq!(sprites.font_height_for_width(320.0), Some(16.0));
        assert_eq!(sprites.font_height_for_width(640.0), Some(25.0));

        // Drive the full production `draw_voice_speakers_retail` path with retail VFS + VguiRuntime
        // (`ClientScheme.res` `"Default"` font + `speaker4.tga` + `icntlk_pl.tga`).
        let mut rt = VguiRuntime::new();
        rt.load_scheme_fonts(&vfs);
        let mut names = BTreeMap::new();
        names.insert(1u8, "RetailPlayer".to_string());
        let mut teams = BTreeMap::new();
        teams.insert(1u8, "CT".to_string());
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        draw_voice_speakers_retail(
            &ctx,
            &names,
            &teams,
            &[1],
            true,
            Some(local),
            Some(speaker),
            sprites.font_height_for_width(screen.width()),
            Some(&mut rt),
            Some(&vfs),
        );
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let mesh_count = out
            .shapes
            .iter()
            .filter(|s| matches!(s.shape, egui::epaint::Shape::Mesh(_)))
            .count();
        assert!(
            mesh_count >= 3,
            "retail voice HUD must emit textured quads for speaker4, ClientScheme text, and icntlk_pl; got {mesh_count}"
        );

        // At `<640` (`320x240`), `font_height_for_width(320.0)` selects `320`'s `16px` (`54px` ack
        // height), placing `icntlk_pl.tga` at `(320 - 32 - 10, 240 - 54 - 32) = (278, 154)`.
        let low_screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 240.0));
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(low_screen),
            ..Default::default()
        });
        draw_voice_speakers_retail(
            &ctx,
            &names,
            &teams,
            &[],
            true,
            Some(local),
            Some(speaker),
            sprites.font_height_for_width(low_screen.width()),
            Some(&mut rt),
            Some(&vfs),
        );
        let mut low_out = ctx.end_pass();
        low_out.textures_delta.clear();
        let low_local = low_out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Mesh(m) if m.texture_id == local.id() => Some(m.calc_bounds()),
                _ => None,
            })
            .expect("320x240 local talking must paint icntlk_pl.tga");
        assert_eq!(low_local.min, Pos2::new(278.0, 154.0));
        assert_eq!(low_local.size(), Vec2::new(32.0, 32.0));
    }
}

#[cfg(test)]
#[path = "gap_regress_d4_hud.rs"]
mod gap_regress_d4_hud;

#[cfg(test)]
#[path = "hud_color_hud_tests.rs"]
mod hud_color_hud_tests;

#[cfg(test)]
#[path = "hud_hostile_tests.rs"]
mod hud_hostile_tests;
