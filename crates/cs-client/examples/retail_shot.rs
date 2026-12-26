//! Renders a fixed view of a map headless and compares it with a lossless capture of retail.
//!
//! A developer tool, not part of the game. It needs a local copy of the original game and writes
//! only the picture named with `--out`; keep that picture outside the repository.
//!
//! ```text
//! retail_shot MAP X Y Z PITCH YAW [--ref shot.bmp] [--out ours.bmp] [--search] [--vm models/v_usp.mdl SEQ FRAME_SEC]
//!             [--gamma 2.5] [--brightness 1] [--ansio 16] [--size 1280x800] [--fov 90]
//!             [--lang NAME] [--hud] [--scene spawn|usp|awp|zoom1|zoom2|duck|knife|he]
//!             [--dialog menu|scores|scores3|buy|pistols|shotguns|equip|team|class|motd|spec|grid-ct|grid-t
//!                       |server|bots|skill|options-bots]
//!             [--cvars "NAME=VALUE;NAME=VALUE"]
//!             [--decal NAME,PIXEL_X,PIXEL_Y[/NAME,X,Y,Z...]] [--frames COUNT]
//!             [--entities]
//!             [--feed ct:NAME/t:NAME/WEAPON[/hs],...]
//!             [--player MODEL,WEAPON_MODEL,X,Y,Z,PITCH,YAW,GAIT_YAW,SEQUENCE,GAIT,GAIT_FRAME] [--shadow]
//!             [--crowd COUNT] [--weather 1|2,SECONDS] [--streak X,Y,Z,X2,Y2,Z2[/X,...]]
//!             [--muzzle-light RADIUS,RED,GREEN,BLUE]
//!             [--rtx 1|2|3]
//!             [--fit X0,Y0,X1,Y1] [--refine] [--near X0,Y0,X1,Y1[/X0,...]]
//! ```
//! `--refine` moves the eye (`--turn`: and turns it) until the parts of the picture named by `--near` are nearest to the
//! reference.
//! `--player` draws a player who holds still and looks along PITCH and YAW; `--fit` moves the turn
//! and the frame of the legs until that part of the picture is nearest to the reference.
//! `--shadow` adds the shadow on the ground. `--crowd` times frames with that many armed players
//! before the camera, and draws nothing else but the map; use a release build.
//! `--decal` puts decals on the wall behind a pixel or at a point of the world. `--frames` draws the
//! picture that many times and prints how long that takes; use a release build.
//! `--streak` draws the streak of a ricochet from one point to another.
//! `--shot X,Y,Z,SCALE,STRENGTH,FROMX,FROMY,FROMZ|...` adds the light of shots.
//! `--rtx` lights it by rays at that quality (needs the feature `rtx`); use it with `--frames`.
//! `--fly X,Y,Z,PITCH,YAW` comes from there in `--fly-frames` pictures; `--fly-out DIR` keeps the last ten.
//! With it `--walk DX,DY,DZ` lets the player of `--player` walk that far to its place.
//! `--tour DIR` takes pictures to four sides from places all over the map instead, `--tour-places` of them.
//! `--tour-clear DIR` does so before one of each kind of thing one can see through; with
//! `--without-clear` those things are missing.
//! `--weather` lets it rain (1) or snow (2) for some seconds before the picture.
//! `--entities` also draws the map's sprites, and its brush entities with their render modes.
//! `--cvars` sets the cvars the HUD and the buy grid are drawn with.
//! X Y Z is the eye. `--search` tries every spawn point of the map instead and keeps the best
//! match. The game folder comes from `CS16_GAMEDIR`.

use std::path::Path;

use cs_assets::bsp::{BspMap, RenderBatch, RenderMode};
use cs_assets::mdl::{BoneEvalParams, StudioModel};
use cs_assets::scheme::SkyboxTextures;
use cs_client::camera::{Camera, SidePlanes};
use cs_client::render::decal_renderer::DecalSpawn;
use cs_client::render::fog::PictureFog;
use cs_client::render::fx_renderer::{FxBeam, FxPoint, FxTex};
use cs_client::render::lighting::DLightPool;
use cs_client::render::mdl_renderer::StudioInstance;
use cs_client::render::scene::{
    EntRenderMode, Glow, GunFlash, ModelHandle, ModelRegistry, RenderEntity, SceneFrame,
    SpriteQuad, StudioShadow, ViewBasis, angle_vectors, studio_matrix, trace_retail_shadow,
};
use cs_client::render::{RenderSettings, Renderer, SceneDynamicData};
use cs_client::view::{burst_light, flashlight, shell_light, studio_player_blend, told_light};
use cs_client::weather::{MapWeather, WEATHER_SPRITES, Weather, WeatherFrame};
use cs_clientcore::tempents::{DynamicLight, FxRandom};
use cs_pm::collision::{Hull, WorldCollision};
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;

/// The rain or snow around a player who stands still, at 100 frames a second.
struct Rain<'a> {
    map: &'a BspMap,
    collision: &'a WorldCollision,
    kind: u8,
    /// The number of the first of the sprites among the models.
    first_sprite: u16,
    eye: Vec3,
    view_angles: Vec3,
    fov: f32,
    aspect: f32,
    leaves: Vec<bool>,
    weather: Weather,
    rng: FxRandom,
    frame: u32,
}

impl Rain<'_> {
    fn step(&mut self) {
        let (map, collision) = (self.map, self.collision);
        let planes = SidePlanes::new(self.eye, self.view_angles, self.fov, self.aspect, false);
        let world = MapWeather {
            world: collision,
            contents: &|at| collision.point_contents(at, Hull::Point),
            box_in_pvs: &|mins, maxs| map.box_in_pvs(&self.leaves, mins, maxs),
            seen: &|at, reach, ball| {
                let half = Vec3::splat(reach);
                let seen = if ball {
                    planes.show_ball(at, reach)
                } else {
                    planes.show_box(at - half, at + half)
                };
                [seen; 2]
            },
        };
        let frame = WeatherFrame {
            now: 1.0 + f64::from(self.frame) * 0.01,
            weather: self.kind,
            strength: 1.0,
            player: self.eye - Vec3::Z * 17.0,
            velocity: Vec3::ZERO,
            watched: None,
            view_angles: self.view_angles,
            gravity: 800.0,
            splash_frames: 14,
        };
        self.weather.step(&frame, &mut self.rng, &world);
        self.frame += 1;
    }

    fn print_counts(&self) {
        for (i, name) in WEATHER_SPRITES.iter().enumerate() {
            let count = self
                .weather
                .quads()
                .iter()
                .filter(|q| q.sprite == i)
                .count();
            eprintln!("{name}: {count}");
        }
    }

    /// What is in the picture, as the client chooses it.
    fn quads(&self) -> Vec<SpriteQuad> {
        let rects = self.map.face_rects();
        let light = |at: Vec3| {
            self.map
                .entity_light(
                    &rects,
                    at - Vec3::Z * 8.0,
                    false,
                    Vec3::ZERO,
                    None,
                    &[1.0; 64],
                )
                .color
                .element_sum()
                / 3.0
        };
        let quads = self.weather.quads().iter();
        quads
            .map(|q| SpriteQuad {
                sprite: ModelHandle(self.first_sprite + q.sprite as u16),
                frame: q.frame as f32,
                origin: q.origin,
                corners: q.corners,
                color: [q.shade.unwrap_or_else(|| light(q.origin)); 3],
                alpha: q.alpha(),
                additive: q.additive,
                distance_sq: q.distance_sq,
                seen: [true; 2],
            })
            .collect()
    }
}

/// Places where a player can stand, as far from each other as possible.
fn places(map: &BspMap, collision: &WorldCollision, count: usize) -> Vec<Vec3> {
    let all: Vec<Vec3> = map
        .leafs
        .iter()
        .skip(1)
        .filter(|l| l.contents == -1)
        .filter_map(|l| {
            let [low, high] = [l.mins, l.maxs].map(|v| Vec3::from(v.map(f32::from)));
            let middle = (low + high) * 0.5;
            let down = middle - Vec3::Z * 1000.0;
            let stand = collision.trace_world(middle, down, Hull::Standing);
            (!stand.start_solid && stand.fraction < 1.0).then(|| stand.end_pos + Vec3::Z * 17.0)
        })
        .collect();
    let mut far = vec![f32::MAX; all.len()];
    let mut out = Vec::new();
    while out.len() < count {
        let Some((i, _)) = far.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else {
            break;
        };
        if far[i] < 32.0 {
            break;
        }
        out.push(all[i]);
        for (f, p) in far.iter_mut().zip(&all) {
            *f = f.min(p.distance(all[i]));
        }
    }
    out
}

/// A place before each kind of thing one can see through, looking at it: `(kind, eye, pitch, yaw)`.
fn before_clear(map: &BspMap, collision: &WorldCollision) -> Vec<(String, Vec3, f32, f32)> {
    let eyes = places(map, collision, 600);
    let mut out: Vec<(String, Vec3, f32, f32)> = Vec::new();
    for e in &map.entities {
        let model = e.get("model").unwrap_or_default();
        let brush = model
            .strip_prefix('*')
            .and_then(|n| map.models.get(n.parse::<usize>().ok()?));
        let mode = e.get_i32("rendermode").unwrap_or(0);
        if !matches!(mode, 1 | 2 | 3 | 5) {
            continue;
        }
        let middle = brush.map_or_else(
            || e.get_vec3("origin").unwrap_or_default(),
            |m| (m.mins + m.maxs) * 0.5,
        );
        let kind = format!(
            "{} {mode} {} {}",
            e.classname(),
            e.get("renderamt").unwrap_or("0"),
            if brush.is_some() { "" } else { model }
        );
        if out.iter().any(|o| o.0 == kind) {
            continue;
        }
        let sees = |eye: &&Vec3| {
            let to = middle + (**eye - middle).clamp_length_max(20.0);
            (60.0..900.0).contains(&eye.distance(middle))
                && collision.trace_world(**eye, to, Hull::Point).fraction >= 1.0
        };
        let near = |a: &&Vec3, b: &&Vec3| a.distance(middle).total_cmp(&b.distance(middle));
        if let Some(&eye) = eyes.iter().filter(sees).min_by(near) {
            let d = (middle - eye).normalize_or(Vec3::X);
            let pitch = -d.z.asin().to_degrees();
            out.push((kind, eye, pitch, d.y.atan2(d.x).to_degrees()));
        }
    }
    out
}

fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// Areas of the reference view, `(name, x0, y0, x1, y1)` at 1280x800.
const AREAS: [(&str, u32, u32, u32, u32); 4] = [
    ("ceiling", 500, 20, 900, 140),
    ("floor", 100, 560, 700, 740),
    ("crates", 1075, 315, 1200, 455),
    ("gun", 790, 520, 960, 780),
];

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

/// `X0,Y0,X1,Y1` of an option.
fn rectangle(text: &str) -> (u32, u32, u32, u32) {
    let v: Vec<u32> = text.split(',').map(|v| v.parse().expect("pixel")).collect();
    (v[0], v[1], v[2], v[3])
}

/// `(exact %, within 3 %, mean signed retail - ours, mean difference)` over a rectangle.
fn compare(
    a: &image::RgbImage,
    b: &image::RgbImage,
    r: (u32, u32, u32, u32),
) -> (f32, f32, f32, f32) {
    let (mut exact, mut near, mut n, mut signed, mut sum) = (0u32, 0u32, 0u32, 0i64, 0u32);
    for y in r.1..r.3.min(a.height()).min(b.height()) {
        for x in r.0..r.2.min(a.width()).min(b.width()) {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
            signed += (0..3)
                .map(|c| i64::from(p[c]) - i64::from(q[c]))
                .sum::<i64>();
            sum += u32::from(d);
            exact += u32::from(d == 0);
            near += u32::from(d <= 3);
            n += 1;
        }
    }
    let n = n.max(1) as f32;
    (
        100.0 * exact as f32 / n,
        100.0 * near as f32 / n,
        signed as f32 / (3.0 * n),
        sum as f32 / n,
    )
}

/// What the HUD shows in one of the retail captures.
struct HudScene {
    money: i32,
    armor: i16,
    seconds: u16,
    /// `(id, script, ammo type, clip, reserve, FOV)`
    weapon: (u8, &'static str, u8, i8, u8, u8),
    defuser: bool,
    pickups: Vec<cs_clientcore::hud::PickupKind>,
}

fn hud_scene(name: &str) -> HudScene {
    use cs_clientcore::hud::PickupKind;

    let usp = (16, "weapon_usp", 6, 12, 24, 90);
    let awp = (18, "weapon_awp", 1, 10, 30, 90);
    let bought = |seconds, weapon| HudScene {
        money: 8875,
        armor: 100,
        seconds,
        weapon,
        defuser: true,
        pickups: Vec::new(),
    };
    let card = |weapon_id| PickupKind::Weapon { weapon_id };
    let ammo = |ammo_id, amount| PickupKind::Ammo { ammo_id, amount };
    match name {
        "bought" => HudScene {
            pickups: vec![
                card(18),
                ammo(1, 10),
                ammo(1, 10),
                ammo(1, 10),
                PickupKind::Item {
                    classname: "item_assaultsuit".into(),
                },
                ammo(11, 1),
                card(25),
                ammo(12, 1),
                card(4),
                ammo(13, 1),
                card(9),
            ],
            ..bought(279, awp)
        },
        "usp" => HudScene {
            money: 16000,
            armor: 0,
            seconds: 284,
            weapon: usp,
            defuser: false,
            pickups: Vec::new(),
        },
        "awp" => bought(276, awp),
        "zoom1" => bought(273, (awp.0, awp.1, awp.2, awp.3, awp.4, 40)),
        "zoom2" => bought(270, (awp.0, awp.1, awp.2, awp.3, awp.4, 10)),
        "duck" => bought(262, (16, "weapon_usp", 6, 11, 24, 90)),
        "knife" => bought(257, (29, "weapon_knife", 255, -1, 0, 90)),
        "he" => bought(254, (4, "weapon_hegrenade", 12, -1, 1, 90)),
        _ => HudScene {
            money: 800,
            armor: 0,
            seconds: 289,
            weapon: usp,
            defuser: false,
            pickups: Vec::new(),
        },
    }
}

/// `--chat "say hello there|radio #Cover_me|* No Time Limit *"`: the chat, oldest first, by a
/// Counter-Terrorist with the name `retail` or by the server.
fn chat_lines(
    loc: &cs_assets::scheme::LocalizationTable,
    titles: &cs_assets::vgui_scripts::TitlesTable,
) -> Vec<cs_client::ui::hud::HudChatEntry> {
    use cs_client::hudtext::format_saytext_with_titles;
    let args: Vec<String> = std::env::args().collect();
    let line = |text: &str| {
        let (token, said) = match text.split_once(' ') {
            Some(("say", said)) => ("#Cstrike_Chat_All", said),
            Some(("radio", said)) => ("#Game_radio", said),
            _ => {
                return cs_client::ui::hud::HudChatEntry {
                    text: text.into(),
                    ..Default::default()
                };
            }
        };
        let params = ["retail".to_string(), said.to_string()];
        cs_client::ui::hud::HudChatEntry {
            text: format_saytext_with_titles(token, &params, Some(loc), Some(titles)),
            team: Some("CT".into()),
            sender: Some("retail".into()),
        }
    };
    arg(&args, "--chat").map_or_else(Vec::new, |chat| chat.split('|').map(line).collect())
}

/// `--feed ct:Ann/t:Bob/ak47/hs,...`: the kills to show, newest last.
fn kill_feed(
    state: &mut cs_clientcore::hud::HudState,
) -> (
    Vec<cs_clientcore::hud::DeathNotice>,
    std::collections::BTreeMap<u8, String>,
) {
    let mut names = std::collections::BTreeMap::new();
    let args: Vec<String> = std::env::args().collect();
    let Some(list) = arg(&args, "--feed") else {
        return (Vec::new(), names);
    };
    let mut slot_of = |label: &str| {
        let (team, name) = label.split_once(':').unwrap_or(("", label));
        if name.is_empty() {
            return 0;
        }
        let known = names.iter().find(|(_, n)| *n == name).map(|(i, _)| *i);
        let index = known.unwrap_or(names.len() as u8);
        names.insert(index, name.to_string());
        let team = if team == "ct" { "CT" } else { "TERRORIST" };
        state.players.entry(index + 1).or_default().team = team.into();
        index + 1
    };
    let mut feed: Vec<_> = list
        .split(',')
        .map(|kill| {
            let part: Vec<&str> = kill.split('/').collect();
            cs_clientcore::hud::DeathNotice {
                killer: slot_of(part[0]),
                victim: slot_of(part[1]),
                headshot: part.get(3) == Some(&"hs"),
                weapon: part[2].to_string(),
                ..Default::default()
            }
        })
        .collect();
    for kill in &mut feed {
        let team = |slot| state.players.get(&slot).map_or(0, |p| p.team_number());
        (kill.killer_team, kill.victim_team) = (team(kill.killer), team(kill.victim));
    }
    (feed, names)
}

/// The HUD of one of the captures at the CT spawn of de_dust2: 100 health, inside the buy zone.
fn spawn_hud(
    vfs: &Vfs,
    [w, h]: [u32; 2],
    eye: Vec3,
    yaw_deg: f32,
    scene: &HudScene,
    dialog: Option<&str>,
    cvars: &str,
) -> (egui::TexturesDelta, Vec<egui::ClippedPrimitive>) {
    use cs_client::ui::hud::{
        HudAnimState, HudExtrasContext, HudSprites, HudView, draw_cs16_hud_with_runtime,
    };
    use cs_clientcore::hud::{CurrentWeapon, HudState, StatusIcon, WeaponInfo};

    let (weapon_id, script, ammo1_type, clip, reserve, fov) = scene.weapon;
    let ctx = egui::Context::default();
    let sprites = HudSprites::load(&ctx, vfs);
    let mut runtime = cs_client::ui::vgui2::VguiRuntime::default();
    runtime.load_scheme_fonts(vfs);
    let mut state = HudState {
        health: 100,
        health_told: true,
        armor: scene.armor,
        armor_told: true,
        armor_type: u8::from(scene.armor > 0),
        money: scene.money,
        round_time: scene.seconds,
        fov,
        current_weapon: Some(CurrentWeapon {
            is_active: true,
            weapon_id,
            clip,
        }),
        ..HudState::default()
    };
    state.weapons.insert(
        weapon_id,
        WeaponInfo {
            name: script.into(),
            ammo1_type,
            ammo1_max: 100,
            ammo2_type: 255,
            ammo2_max: 255,
            slot: 1,
            position: 4,
            weapon_id,
            flags: 0,
        },
    );
    state.ammo.insert(ammo1_type, reserve);
    for (id, name, ammo1_type) in [
        (25, "weapon_flashbang", 11),
        (4, "weapon_hegrenade", 12),
        (9, "weapon_smokegrenade", 13),
    ] {
        let mut info = state.weapons[&weapon_id].clone();
        (info.weapon_id, info.ammo1_type) = (id, ammo1_type);
        info.name = name.into();
        state.weapons.entry(id).or_insert(info);
        state.ammo.entry(ammo1_type).or_insert(1);
    }
    state.pickups.extend(scene.pickups.iter().cloned());
    let mut pickups = cs_client::ui::hud::PickupHistory::default();
    pickups.update(&mut state, Some(&sprites), h as f32, 0.0, 0.0, 5.0);
    if scene.defuser {
        state.status_icons.set(
            "defuser",
            StatusIcon {
                status: 1,
                color: Some([0, 160, 0]),
            },
        );
    }
    state.status_icons.set(
        "buyzone",
        StatusIcon {
            status: 1,
            color: Some([0, 160, 0]),
        },
    );
    let spectating = dialog == Some("spec");
    if spectating {
        state.hud_texts.push_back(cs_clientcore::hud::HudTextEntry {
            text: "#Spec_Duck".into(),
            args: Vec::new(),
            style: 1,
            source: cs_clientcore::hud::HudTextSource::ClientHint,
            received_at: -2.0,
        });
    }
    let titles = cs_assets::vgui_scripts::TitlesTable::load(vfs);
    let language = cs_assets::vgui_font::font_language();
    let loc = cs_assets::scheme::LocalizationTable::load_language(vfs, &language);
    let (feed, names) = kill_feed(&mut state);
    let owned = std::iter::once(weapon_id).collect();
    let view = HudView {
        hud: &state,
        now: 0.0,
        time_sec: 0.0,
        names: &names,
        owned: &owned,
        feed: &feed,
        chat: &[],
        center: spectating.then_some("#Spec_Mode1"),
        weapon_switch_timer: 0.0,
        alive: !spectating,
        suit: true,
        scoped: fov < 45,
        origin: eye - Vec3::Z * 17.0,
        yaw_deg,
    };
    // The zoom captures were taken right after the zoom, the others long after the last shot.
    let anim = HudAnimState {
        ammo_fade: if fov < 45 { 200.0 } else { 0.0 },
        ..HudAnimState::default()
    };
    let chat = chat_lines(&loc, &titles);
    let mut chosen = cs_cvar::CVarRegistry::new_with_defaults();
    for (name, value) in cvars.split(';').filter_map(|pair| pair.split_once('=')) {
        if chosen.get(name).is_none() {
            chosen.register(name, "-1", cs_cvar::CVarFlags::NONE, "");
        }
        chosen.set(name, value);
    }
    let mut extras = HudExtrasContext {
        hud_draw: true,
        anim: Some(&anim),
        chat_entries: Some(&chat),
        chat_over_bar: spectating,
        pickup_history: pickups.slots(),
        titles: Some(&titles),
        loc: Some(&loc),
        observer_mode: i32::from(spectating),
        local_team: Some("CT"),
        ..HudExtrasContext::default()
    };
    if !cvars.is_empty() {
        extras.apply_cvars(&chosen);
    }
    let mut out = (egui::TexturesDelta::default(), Vec::new());
    // Fonts are measured in the first pass. `scores3` is the board held for a while, and the rows
    // of the game menu need a moment to come up.
    let (passes, step) = match dialog {
        Some("scores3") => (12, 0.2),
        Some("menu") => (3, 1.0),
        Some("server" | "bots" | "skill" | "options-bots") => (4, 0.1),
        _ => (2, 0.0),
    };
    let mut game_menu = cs_client::ui::main_menu::MainMenuUi::default();
    game_menu.load_resources(vfs, &language);
    let mut options = cs_client::ui::options::OptionsUi::default();
    let mut menu = cs_client::ui::screens::buy_team_class::BuyClassTeamMenuUi::default();
    for pass in 0..passes {
        let input = egui::RawInput {
            time: Some(f64::from(pass) * step),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32, h as f32),
            )),
            ..egui::RawInput::default()
        };
        ctx.begin_pass(input);
        if let Some(window @ ("menu" | "server" | "bots" | "skill" | "options-bots")) = dialog {
            use cs_client::ui::main_menu::MainMenuRenderCtx;
            // The captures have the fonts of a russian Steam and english texts.
            let loc = cs_assets::scheme::LocalizationTable::load_language(vfs, "english");
            let palette = cs_client::ui::vgui_theme::VguiPalette::from(
                cs_assets::scheme::VguiColors::load(vfs),
            );
            match window {
                "server" => game_menu.new_game_open = true,
                "bots" => game_menu.open_new_game_bots_tab(),
                "skill" => game_menu.open_new_game_bot_skill_tab(),
                _ => {}
            }
            let menu_ctx = MainMenuRenderCtx {
                loading: false,
                vfs: Some(vfs),
                loc: Some(&loc),
                available_maps: &[],
                in_game: true,
                background: None,
                steam_icon: None,
                palette,
                has_keys: true,
            };
            if window == "options-bots" {
                use cs_client::ui::options::{OptionsRenderCtx, OptionsTab};
                (options.open, options.tab) = (true, OptionsTab::Bots);
                let options_ctx = OptionsRenderCtx {
                    vfs: Some(vfs),
                    loc: Some(&loc),
                    palette,
                    steam_icon: None,
                };
                options.show(&ctx, &mut runtime, &mut chosen, &options_ctx);
            } else {
                game_menu.show(&ctx, &mut runtime, &mut chosen, &menu_ctx);
            }
            let full = ctx.end_pass();
            out.0.append(full.textures_delta);
            out.1 = ctx.tessellate(full.shapes, 1.0);
            continue;
        }
        draw_cs16_hud_with_runtime(
            &ctx,
            Some(&sprites),
            &view,
            &extras,
            &mut runtime,
            Some(vfs),
        );
        if let Some(name) = dialog {
            if let Some(team) = name.strip_prefix("grid-") {
                let mut parts = team.split(':');
                let is_ct = parts.next() == Some("ct");
                let keys = parts.next().unwrap_or("");
                let hud = grid_hud(&state);
                let grid = cs_client::ui::screens::BuyGridCtx {
                    have: cs_client::ui::screens::Belongings::new(&hud, GRID_WEAPONS, false),
                    time_left: Some(67.0),
                    sprites: Some(&sprites),
                    text_menu: None,
                    has_keys: true,
                    look: cs_client::ui::screens::BuyGridLook::from_cvars(&chosen),
                };
                let money = scene.money;
                show_grid(
                    &ctx,
                    &mut runtime,
                    &mut menu,
                    vfs,
                    (is_ct, keys, money),
                    &grid,
                );
            } else {
                show_dialog(&ctx, &mut runtime, &mut menu, vfs, name, scene.money);
            }
        }
        let full = ctx.end_pass();
        out.0.append(full.textures_delta);
        out.1 = ctx.tessellate(full.shapes, 1.0);
    }
    out
}

/// A USP, an AK-47 and a flash grenade.
const GRID_WEAPONS: u32 = 1 << 16 | 1 << 28 | 1 << 25;

/// The player of `--dialog grid-ct` and `grid-t` has worn a vest and shot a clip.
fn grid_hud(hud: &cs_clientcore::hud::HudState) -> cs_clientcore::hud::HudState {
    let mut hud = hud.clone();
    hud.armor = 100;
    hud.armor_type = 0;
    let mut info = hud.weapons.values().next().expect("a weapon").clone();
    for (id, kind, most, reserve) in [(16, 6, 100, 76), (28, 2, 90, 60), (25, 11, 2, 1)] {
        (info.weapon_id, info.ammo1_type, info.ammo1_max) = (id, kind, most);
        hud.weapons.insert(id, info.clone());
        hud.ammo.insert(kind, reserve);
    }
    hud
}

/// The buy menu of `cl_buymenu_style 1`; `grid-ct:3` has the third column chosen.
fn show_grid(
    ctx: &egui::Context,
    runtime: &mut cs_client::ui::vgui2::VguiRuntime,
    menu: &mut cs_client::ui::screens::BuyClassTeamMenuUi,
    vfs: &Vfs,
    (is_ct, page, money): (bool, &str, i32),
    grid: &cs_client::ui::screens::BuyGridCtx<'_>,
) {
    use cs_client::ui::screens::{BuyMenuRenderCtx, VguiMenuKind};
    let language = cs_assets::vgui_font::font_language();
    let loc = cs_assets::scheme::LocalizationTable::load_language(vfs, &language);
    let b = BuyMenuRenderCtx {
        vfs: Some(vfs),
        loc: Some(&loc),
        map_name: "de_dust2",
        is_ct,
        allowed_keys: 0x3FF,
        can_cancel: true,
        money,
    };
    let kind = match page {
        "1" => VguiMenuKind::BuyEquipment,
        "2" => VguiMenuKind::BuyPistols,
        "3" => VguiMenuKind::BuyShotguns,
        "4" => VguiMenuKind::BuyRifles,
        _ => VguiMenuKind::Buy,
    };
    menu.open_kind(kind, is_ct);
    menu.show_styled(ctx, runtime, &b, Some(grid));
}

/// A dialog over the HUD: `scores` is the board of retail-scores.bmp, one player with a kit.
fn show_dialog(
    ctx: &egui::Context,
    runtime: &mut cs_client::ui::vgui2::VguiRuntime,
    menu: &mut cs_client::ui::screens::buy_team_class::BuyClassTeamMenuUi,
    vfs: &Vfs,
    name: &str,
    money: i32,
) {
    use cs_client::ui::scoreboard::{ScoreRow, ScoreboardRenderCtx, show_scoreboard_vgui};
    use cs_client::ui::screens::buy_team_class::{BuyMenuRenderCtx, VguiMenuKind};
    use cs_client::ui::screens::motd::{MotdRenderCtx, MotdVguiUi};

    let language = cs_assets::vgui_font::font_language();
    let loc = cs_assets::scheme::LocalizationTable::load_language(vfs, &language);
    let kind = match name {
        "scores" | "scores3" => None,
        "loading" => {
            let mut ui = cs_client::ui::screens::LoadingDialogUi {
                visible: true,
                status_text: "Validating game resources...".into(),
                progress: 0.34,
                ..Default::default()
            };
            let icon = cs_client::ui::vgui_assets::VguiAssetBank::load(ctx, Some(vfs)).steam_icon;
            let loc = cs_assets::scheme::LocalizationTable::load_language(vfs, "english");
            let palette = cs_client::ui::vgui_theme::VguiPalette::from(
                cs_assets::scheme::VguiColors::load(vfs),
            );
            let d = cs_client::ui::screens::DialogRenderCtx {
                vfs: Some(vfs),
                loc: Some(&loc),
                palette,
                steam_icon: icon.as_ref(),
            };
            ui.show(ctx, runtime, &d);
            return;
        }
        "spec" => {
            use cs_client::ui::screens::{SpectatorMode, SpectatorRenderCtx, SpectatorTarget};
            let spectated = SpectatorRenderCtx {
                vfs: Some(vfs),
                loc: Some(&loc),
                map_name: "de_dust2",
                round_timer_secs: Some(256),
                target: Some(SpectatorTarget {
                    name: "feel".into(),
                    health: 100,
                    team_id: 2,
                }),
                ..Default::default()
            };
            let mut ui = cs_client::ui::screens::SpectatorVguiUi::default();
            ui.mode = SpectatorMode::ChaseLocked;
            let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
            ui.show(ctx, runtime, &mut cvars, &spectated);
            return;
        }
        "motd" => {
            let raw = vfs.read_bytes("motd.txt").expect("motd.txt");
            let motd = MotdRenderCtx {
                vfs: Some(vfs),
                loc: Some(&loc),
                hostname: "Half-Life",
            };
            let mut ui = MotdVguiUi::default();
            ui.open_motd(&String::from_utf8_lossy(&raw));
            ui.show(ctx, runtime, &motd);
            return;
        }
        "buy" => Some(VguiMenuKind::Buy),
        "team" => Some(VguiMenuKind::Team),
        "class" => Some(VguiMenuKind::ClassCt),
        "pistols" => Some(VguiMenuKind::BuyPistols),
        "shotguns" => Some(VguiMenuKind::BuyShotguns),
        "equip" => Some(VguiMenuKind::BuyEquipment),
        _ => panic!("unknown dialog {name}"),
    };
    if let Some(kind) = kind {
        let buy = BuyMenuRenderCtx {
            vfs: Some(vfs),
            loc: Some(&loc),
            map_name: "de_dust2",
            is_ct: true,
            // Both teams, automatic choice and spectators.
            allowed_keys: 0x33,
            can_cancel: !matches!(kind, VguiMenuKind::Team | VguiMenuKind::ClassCt),
            money,
        };
        menu.open_kind(kind, true);
        menu.show(ctx, runtime, &buy);
        return;
    }
    let players = [ScoreRow {
        slot: 0,
        name: "retail".into(),
        frags: 0,
        deaths: 0,
        ping: 0,
        team: "CT".into(),
        dead: false,
        bomb: false,
        vip: false,
        defuser: true,
        bot: false,
    }];
    let health = [(1, 100)].into();
    let money = [(1, 8875)].into();
    let board = ScoreboardRenderCtx {
        vfs: Some(vfs),
        loc: Some(&loc),
        hostname: "Half-Life",
        map_name: "de_dust2",
        ct_score: 0,
        t_score: 0,
        players: &players,
        local_slot: Some(0),
        short_headers: false,
        show_health: true,
        show_money: true,
        player_health: Some(&health),
        player_money: Some(&money),
        fallback_palette: cs_client::ui::vgui_assets::ClientPalette::from(
            cs_assets::scheme::ClientVguiColors::default(),
        ),
    };
    show_scoreboard_vgui(ctx, runtime, &board);
}

/// The sprites and brushes of the entity list as they are at the start of the map.
fn map_entities(map: &BspMap, names: &mut Vec<String>) -> Vec<RenderEntity> {
    let mut entities = Vec::new();
    for e in &map.entities {
        let num = |key: &str| e.get(key).and_then(|v| v.trim().parse::<f32>().ok());
        let vec = |key: &str| {
            let v: Vec<f32> = e
                .get(key)
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            <[f32; 3]>::try_from(v).map_or(Vec3::ZERO, Vec3::from)
        };
        let class = e.classname();
        let Some(model) = e.get("model") else {
            continue;
        };
        let sprite = class == "env_sprite" || class == "env_glow";
        let hidden = class.starts_with("trigger_")
            || [
                "buyzone",
                "bomb_target",
                "ladder",
                "rescue",
                "escape",
                "vip",
                "grencatch",
            ]
            .iter()
            .any(|part| class.contains(part));
        let off = class == "env_sprite"
            && e.get("targetname").is_some()
            && num("spawnflags").unwrap_or(0.0) as i32 & 1 == 0;
        if off || hidden || !(sprite || model.starts_with('*')) {
            continue;
        }
        let index = entities.len() as u16 + 1;
        let mut out = RenderEntity::new(index, ModelHandle(names.len() as u16), vec("origin"));
        names.push(model.to_lowercase());
        if sprite {
            out.angles = vec("angles");
        }
        out.rendermode = EntRenderMode::from_raw(num("rendermode").unwrap_or(0.0) as u8);
        out.renderamt = num("renderamt").unwrap_or(0.0) as u8;
        out.rendercolor = vec("rendercolor").to_array().map(|v| v as u8);
        out.renderfx = num("renderfx").unwrap_or(0.0) as u8;
        out.scale = num("WaveHeight").map_or(num("scale").unwrap_or(0.0), |h| h * 0.125);
        out.solid = if sprite { 0 } else { 4 };
        entities.push(out);
    }
    entities
}

/// The pictures of `--fight`, and for each how many shots, sparks and explosions start in it.
#[cfg(feature = "rtx")]
fn film_fight(
    renderer: &mut Renderer,
    (cam, settings): (&Camera, &mut RenderSettings),
    vfs: &Vfs,
    collision: &WorldCollision,
    (fighters, count): (usize, u32),
    blasts: &[RenderEntity],
    dir: &str,
) {
    let trace = |a: Vec3, b: Vec3| collision.trace_world(a, b, Hull::Point);
    let mut rng = FxRandom::new(7);
    let mut any = |low: f32, high: f32| rng.float(low, high);
    let mut places = Vec::new();
    for _ in 0..fighters * 200 {
        let way = Vec3::new(any(-700.0, 700.0), any(-700.0, 700.0), any(-40.0, 40.0));
        let at = cam.position + way;
        if places.len() < fighters && trace(at, at + Vec3::Z * 10.0).fraction >= 1.0 {
            let turn = any(0.0, std::f32::consts::TAU);
            places.push((
                at,
                Vec3::new(turn.cos(), turn.sin(), 0.0),
                any(0.0, 120.0) as u32,
            ));
        }
    }
    for i in 0..count {
        let mut cam = cam.clone();
        cam.yaw_deg += 25.0 * (i as f32 / 90.0).sin();
        settings.time_sec = 1.0 + i as f32 / 60.0;
        let (mut flashes, mut streaks, mut begins) = (Vec::new(), Vec::new(), 0);
        for &(at, way, first) in &places {
            // Bursts of eight shots, ten in a second.
            let age = (i + first) % 120;
            let (shot, of) = (age / 6, age % 6);
            if shot >= 9 {
                continue;
            }
            begins += u32::from(of == 0 && shot < 8);
            let left = 1.0 - of as f32 / 60.0 / 0.045;
            if left > 0.0 && shot < 8 {
                flashes.push(GunFlash {
                    at: at + way * 20.0,
                    from: at,
                    scale: 0.4,
                    strength: left * left,
                    gun: (u16::MAX, 0),
                });
            }
            let hit = trace(at, at + way * 2000.0).end_pos;
            let mut streak = |start: Vec3, end: Vec3, much: f32| {
                streaks.push(FxBeam {
                    tex: FxTex::Dot,
                    color: [0.0, 0.0, 0.0, 1.0],
                    ..FxBeam::flat(start, end, 1.0, [much, much * 0.65, much * 0.07, 1.0], true)
                });
            };
            for k in 0..4 {
                let side = way.cross(Vec3::Z) * (k as f32 - 1.5) + Vec3::Z * (2.0 - of as f32);
                let from = hit - way * (2.0 + of as f32) + side * of as f32;
                streak(from, from + side * 2.0 - way, 1.0 - of as f32 / 6.0);
            }
            if shot % 4 == 0 {
                let far = (of as f32 * 120.0).min(at.distance(hit));
                streak(
                    at + way * far,
                    at + way * (far + 80.0).min(at.distance(hit)),
                    1.0,
                );
            }
        }
        // Each lasts a second.
        let mut shown = Vec::new();
        if let Some(e) = blasts.get((i / 90) as usize % blasts.len().max(1)) {
            begins += u32::from(i % 90 == 0);
            let mut e = e.clone();
            e.frame = (i % 90) as f32 / 4.0;
            shown.extend((e.frame < 15.0).then_some(e));
        }
        renderer.set_entity_scene(Some(SceneFrame {
            time: settings.time_sec,
            view: ViewBasis::from_angles(cam.position, Vec3::new(cam.pitch_deg, cam.yaw_deg, 0.0)),
            entities: shown,
            shadows: Vec::new(),
            quads: Vec::new(),
        }));
        let scene = SceneDynamicData {
            beams: &streaks,
            flashes: &flashes,
            vfs: Some(vfs),
            ..SceneDynamicData::default()
        };
        renderer
            .render_frame(&cam, settings, &scene, Default::default(), &[], 1.0, None)
            .expect("frame");
        println!(
            "picture {i} begins {begins} lamps {}",
            renderer.traced_lamps().len()
        );
        let (w, h, rgba) = renderer.readback_offscreen_rgba().expect("readback");
        image::RgbaImage::from_raw(w, h, rgba)
            .expect("size")
            .save(format!("{dir}/{i:03}.png"))
            .expect("save");
    }
}

/// A player who holds still, from the numbers of `--player` after the two models.
fn still_player(models: [ModelHandle; 2], numbers: &[f32]) -> RenderEntity {
    let &[x, y, z, pitch, yaw, gait_yaw, sequence, gait, gait_frame] = numbers else {
        panic!("--player needs 9 numbers, got {}", numbers.len());
    };
    let mut out = RenderEntity::new(40, models[0], Vec3::new(x, y, z));
    let turn = ((yaw - gait_yaw) / 90.0 * 128.0 + 127.0).clamp(0.0, 255.0);
    out.player = true;
    out.attached = Some(models[1]);
    out.angles = Vec3::new(0.0, gait_yaw, 0.0);
    out.blending = [(255.0 - turn) as u8, studio_player_blend(-pitch / 3.0)];
    out.sequence = sequence as i32;
    out.gait = Some((gait as i32, gait_frame));
    out.controllers = [127; 4];
    out
}

/// The shadow under a player: a sprite below the pelvis, as the client places it.
fn ground_shadow(
    model: &StudioModel,
    player: &RenderEntity,
    world: &WorldCollision,
    sprite: ModelHandle,
) -> Option<StudioShadow> {
    let bones = model.evaluate_bones_full(&BoneEvalParams {
        sequence: player.sequence as usize,
        blending: player.blending,
        gait: player
            .gait
            .map(|(sequence, frame)| (sequence as usize, frame)),
        ..BoneEvalParams::default()
    });
    let place = studio_matrix(player.origin, player.angles, player.scale);
    let pelvis = place * bones[model.pelvis_bone_index()?];
    trace_retail_shadow(world, pelvis.w_axis.truncate(), 20.0, sprite)
}

/// All player and all held weapon models of the game, added to `names`.
fn crowd_model_names(vfs: &Vfs, names: &mut Vec<String>) -> [Vec<ModelHandle>; 2] {
    let players = [
        "arctic", "gign", "gsg9", "guerilla", "leet", "sas", "terror", "urban", "vip",
    ]
    .map(|name| format!("models/player/{name}/{name}.mdl"));
    let weapons = vfs.list_dir("models", Some("mdl")).into_iter();
    let weapons = weapons.filter(|name| name.starts_with("p_") && !name.contains("shield"));
    let mut add = |name: String| {
        names.push(name);
        ModelHandle(names.len() as u16 - 1)
    };
    [
        players.into_iter().map(&mut add).collect(),
        weapons.map(|name| add(format!("models/{name}"))).collect(),
    ]
}

/// `--crowd N`: running players in rows before the camera, and how long their frames take.
struct Crowd {
    size: usize,
    models: [Vec<ModelHandle>; 2],
    eye: Vec3,
    pitch: f32,
    yaw: f32,
}

impl Crowd {
    fn players(
        &self,
        size: usize,
        armed: bool,
        now: f32,
        floor: &dyn Fn(Vec3) -> Vec3,
    ) -> Vec<RenderEntity> {
        let view = ViewBasis::from_angles(self.eye, Vec3::new(0.0, self.yaw, 0.0));
        let [players, weapons] = &self.models;
        (0..size)
            .map(|i| {
                let (row, column) = (i / 8, i % 8);
                let ahead = 150.0 + 60.0 * row as f32;
                let aside = (column as f32 - 3.5) * 40.0 + (row % 2) as f32 * 20.0;
                let feet = floor(self.eye + view.forward * ahead + view.right * aside);
                let mut e = still_player(
                    [players[i % players.len()], weapons[i % weapons.len()]],
                    &[
                        feet.x,
                        feet.y,
                        feet.z + 36.0,
                        0.0,
                        self.yaw + 180.0 + 11.0 * i as f32,
                        self.yaw + 170.0 + 11.0 * i as f32,
                        (10 + i % 60) as f32,
                        4.0,
                        (now * 30.0 + i as f32) % 20.0,
                    ],
                );
                e.index = i as u16 + 2;
                e.prev_sequence = Some((1, 0.0, 0.5));
                e.attached = e.attached.filter(|_| armed);
                e
            })
            .collect()
    }

    /// More effects than an explosion in the rain has: 4096 particles, 512 tracers, 64 beams and
    /// 600 pieces of rain, in the order in which the client collects them.
    fn effects(&self) -> (Vec<FxBeam>, Vec<FxPoint>) {
        let view = ViewBasis::from_angles(self.eye, Vec3::new(self.pitch, self.yaw, 0.0));
        let at = |i: usize| {
            let [ahead, aside, up] =
                [97, 61, 37].map(|step| (i * step % 1009) as f32 / 1009.0 - 0.5);
            self.eye
                + view.forward * (300.0 + 200.0 * ahead)
                + view.right * (300.0 * aside)
                + Vec3::Z * (200.0 * up)
        };
        let line = |i: usize, width: f32, color: [f32; 4], additive: bool| {
            FxBeam::flat(at(i), at(i) - Vec3::Z * 40.0, width, color, additive)
        };
        let beams = (0..64).map(|i| line(i, 4.0, [0.2, 0.2, 0.8, 1.0], true));
        let rain = (0..300).map(|i| line(i, 0.5, [0.7, 0.8, 0.9, 0.4], false));
        let tracers = (0..512).map(|i| FxBeam {
            tex: FxTex::Dot,
            ..line(i, 1.5, [0.8, 0.6, 0.2, 1.0], true)
        });
        let point = |i: usize, dot: bool| FxPoint {
            origin: at(i),
            size: 1.5,
            color: [0.9, 0.7, 0.3, if dot { 1.0 } else { 0.5 }],
            additive: false,
            dot,
        };
        (
            beams.chain(rain).chain(tracers).collect(),
            (0..300)
                .map(|i| point(i, false))
                .chain((0..4096).map(|i| point(i, true)))
                .collect(),
        )
    }

    fn time(
        &self,
        renderer: &mut Renderer,
        vfs: &Vfs,
        settings: &RenderSettings,
        floor: &dyn Fn(Vec3) -> Vec3,
    ) {
        let cam = Camera {
            position: self.eye,
            yaw_deg: self.yaw,
            pitch_deg: self.pitch,
            roll_deg: 0.0,
        };
        let (beams, points) = self.effects();
        println!("milliseconds: encode and submit (CPU), then until the GPU is done");
        for (label, size, armed) in [
            ("no player", 0, false),
            ("first frame", self.size, true),
            ("unarmed", self.size, false),
            ("effects", self.size, true),
            ("half of them out of view", self.size, true),
            ("armed", self.size, true),
        ] {
            let effects = label == "effects";
            let scene = SceneDynamicData {
                vfs: Some(vfs),
                beams: if effects { &beams } else { &[] },
                points: if effects { &points } else { &[] },
                ..SceneDynamicData::default()
            };
            let frames = if label == "first frame" { 1 } else { 600 };
            let (mut cpu, mut all) = (Vec::new(), Vec::new());
            for frame in 0..frames {
                let now = 1.0 + frame as f32 / 100.0;
                let mut entities = self.players(size, armed, now, floor);
                if label.starts_with("half") {
                    for e in entities.iter_mut().step_by(2) {
                        e.seen = [false; 2];
                    }
                }
                renderer.set_entity_scene(Some(SceneFrame {
                    time: now,
                    view: ViewBasis::from_angles(self.eye, Vec3::new(self.pitch, self.yaw, 0.0)),
                    entities,
                    shadows: Vec::new(),
                    quads: Vec::new(),
                }));
                let start = std::time::Instant::now();
                renderer
                    .render_frame(&cam, settings, &scene, Default::default(), &[], 1.0, None)
                    .expect("frame");
                cpu.push(start.elapsed().as_secs_f64() * 1000.0);
                renderer
                    .device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("GPU");
                all.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            // The first frames after a change grow buffers; "first frame" shows them.
            let skip = if frames > 1 { 20 } else { 0 };
            let numbers = [cpu, all].map(|mut times| {
                let mut times = times.split_off(skip);
                times.sort_by(f64::total_cmp);
                let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
                format!(
                    "{:6.2} median {:6.2} p99 {:6.2} max",
                    at(0.5),
                    at(0.99),
                    at(1.0)
                )
            });
            let stats = renderer.last_frame_stats();
            println!(
                "{label:12} {} | {} | {} draws, {} of models, {} kB up",
                numbers[0],
                numbers[1],
                stats.draw_calls,
                stats.mdl_draw_calls,
                stats.bytes_uploaded / 1024
            );
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| -> f32 { args[i].parse().expect("number") };
    let opt =
        |name: &str, default: f32| arg(&args, name).map_or(default, |v| v.parse().expect(name));
    let (w, h) = arg(&args, "--size")
        .and_then(|s| s.split_once('x'))
        .map_or((1280, 800), |(w, h)| {
            (w.parse().unwrap(), h.parse().unwrap())
        });
    let gamedir = std::env::var("CS16_GAMEDIR").expect("CS16_GAMEDIR");
    let mut vfs =
        Vfs::discover(Some(Path::new(&gamedir)), VfsConfig::default()).expect("game folder");
    vfs.set_language(Some(arg(&args, "--lang").unwrap_or("russian")));
    let mut map = BspMap::load(&vfs, &args[0]).expect("map");
    let sky = SkyboxTextures::load(&vfs, &map.skyname);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
    let mut renderer = Renderer::new_headless(w, h).expect("GPU");
    let before_clear = before_clear(&map, &WorldCollision::from_bsp(&map));
    let without_clear = args.iter().any(|a| a == "--without-clear");
    if without_clear {
        let clear = |b: &&mut RenderBatch| {
            matches!(
                b.render_mode,
                RenderMode::Transparent | RenderMode::Additive
            )
        };
        for batch in map.batches.iter_mut().filter(clear) {
            batch.index_count = 0;
        }
        map.entities.retain(|e| {
            e.get("model").is_none_or(|m| m.starts_with('*'))
                || !matches!(e.get_i32("rendermode"), Some(1 | 2 | 3 | 5))
        });
    }
    renderer.load_map(&map, &sky);
    // The server sends the `MaxRange` of the map as `sv_zmax`.
    let world = map.entities.iter().find(|e| e.classname() == "worldspawn");
    if let Some(range) = world.and_then(|e| e.get_f32("maxrange")) {
        renderer.set_z_far(range);
    }
    let reference = arg(&args, "--ref").map(|p| image::open(p).expect("reference").to_rgb8());
    let vm = args.iter().position(|a| a == "--vm");

    let hud = args.iter().any(|a| a == "--hud");
    cs_assets::vgui_font::set_font_language(arg(&args, "--lang").unwrap_or("russian"));
    let scene_def = hud_scene(arg(&args, "--scene").unwrap_or("spawn"));
    let mut settings = RenderSettings {
        gamma: opt("--gamma", 2.5),
        brightness: opt("--brightness", 1.0),
        anisotropy: opt("--ansio", 16.0) as u16,
        msaa_samples: opt("--msaa", 4.0) as u32,
        time_sec: opt("--time", 1.0),
        fog: if args.iter().any(|a| a == "--underwater") {
            PictureFog::under_water()
        } else {
            PictureFog::default()
        },
        fov_deg: opt("--fov", f32::from(scene_def.weapon.5)),
        ..RenderSettings::default()
    };
    let collision = WorldCollision::from_bsp(&map);
    let mut names = vec![String::new(), format!("maps/{}.bsp", map.name)];
    let mut entities = args
        .iter()
        .any(|a| a == "--entities")
        .then(|| map_entities(&map, &mut names));
    let player = arg(&args, "--player").map(|player| {
        let mut parts = player.split(',');
        let models = [(); 2].map(|()| {
            names.push(parts.next().expect("model").to_lowercase());
            ModelHandle(names.len() as u16 - 1)
        });
        let numbers: Vec<f32> = parts.map(|v| v.parse().expect("number")).collect();
        (models, numbers)
    });
    if player.is_some() {
        entities.get_or_insert_default();
    }
    let laser = names.len() as u16;
    names.push("sprites/laserbeam.spr".into());
    // SPRITE,X,Y,Z,FRAME,SCALE|..., and one more number for a glow of this strength
    for fire in arg(&args, "--fire").iter().flat_map(|f| f.split('|')) {
        let (sprite, rest) = fire
            .split_once(',')
            .expect("--fire SPRITE,X,Y,Z,FRAME,SCALE");
        let n: Vec<f32> = rest
            .split(',')
            .map(|v| v.parse().expect("number"))
            .collect();
        names.push(sprite.to_lowercase());
        let model = ModelHandle(names.len() as u16 - 1);
        let at = Vec3::new(n[0], n[1], n[2]);
        let mut out = RenderEntity::new(cs_client::view::FIRST_TEMPENT, model, at);
        out.rendermode = EntRenderMode::TransAdd;
        out.frame = n[3];
        out.scale = n[4];
        if let Some(&much) = n.get(5) {
            out.rendermode = EntRenderMode::Glow;
            out.renderamt = much as u8;
        }
        entities.get_or_insert_default().push(out);
    }
    let weather = arg(&args, "--weather").map(|weather| {
        let (kind, seconds) = weather.split_once(',').expect("KIND,SECONDS");
        let first = names.len() as u16;
        names.extend(WEATHER_SPRITES.map(String::from));
        entities.get_or_insert_default();
        (
            kind.parse::<u8>().expect("kind"),
            seconds.parse::<f32>().expect("seconds"),
            first,
        )
    });
    let shadow = player
        .as_ref()
        .filter(|_| args.iter().any(|a| a == "--shadow"))
        .map(|(models, _)| {
            names.push("sprites/shadow_circle.spr".into());
            let path = &names[usize::from(models[0].0)];
            (
                StudioModel::load(&vfs, path).expect("player model"),
                ModelHandle(names.len() as u16 - 1),
            )
        });
    let crowd_size = opt("--crowd", 0.0) as usize;
    let crowd_models = if crowd_size > 0 {
        crowd_model_names(&vfs, &mut names)
    } else {
        Default::default()
    };
    let mut models = ModelRegistry::from_precache(&names);
    let bounds: Vec<_> = map.models.iter().map(|m| (m.mins, m.maxs)).collect();
    models.set_brush_bounds(&bounds);
    renderer.set_model_registry(models);
    if crowd_size > 0 {
        let crowd = Crowd {
            size: crowd_size,
            models: crowd_models,
            eye: Vec3::new(num(1), num(2), num(3)),
            pitch: num(4),
            yaw: num(5),
        };
        let floor = |at: Vec3| {
            let down = at - Vec3::Z * 500.0;
            collision.trace_world(at, down, Hull::Point).end_pos
        };
        crowd.time(&mut renderer, &vfs, &settings, &floor);
        if let Some(out) = arg(&args, "--out") {
            let (w, h, rgba) = renderer.readback_offscreen_rgba().expect("readback");
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba).expect("size"))
                .to_rgb8()
                .save(out)
                .expect("save");
        }
        return;
    }
    let mut decals_placed = false;
    let frames = opt("--frames", 0.0) as usize;
    let player_legs = player.as_ref().map_or([0.0; 2], |(_, n)| [n[5], n[8]]);
    let mut shoot = |eye: Vec3, pitch: f32, yaw: f32, legs: [f32; 2]| -> image::RgbImage {
        let cam = Camera {
            position: eye,
            yaw_deg: yaw,
            pitch_deg: pitch,
            roll_deg: 0.0,
        };
        // The knife is modelled for the right hand, the guns are mirrored.
        let mirrored = vm.is_some_and(|at| !args[at + 1].contains("v_knife"));
        let viewmodel = vm.map(|at| StudioInstance {
            model_path: args[at + 1].as_str(),
            transform: cs_client::render::mdl_renderer::viewmodel_transform_with_angles(
                // The eye is moved by 1/32 off the node planes, the gun is not.
                eye - Vec3::splat(1.0 / 32.0) - Vec3::Z * opt("--vmdrop", 1.0),
                yaw,
                pitch,
                0.0,
                Vec3::ZERO,
                mirrored,
            ),
            sequence: args[at + 2].parse().expect("sequence"),
            now: args[at + 3].parse().expect("seconds"),
            flip_winding: mirrored,
            ..StudioInstance::default()
        });
        // The light of a shot sits at the first attachment of the gun, key 0x1000.
        let elights: Vec<DynamicLight> = arg(&args, "--muzzle-light")
            .map(|light| {
                let v: Vec<f32> = light
                    .split(',')
                    .map(|v| v.parse().expect("number"))
                    .collect();
                DynamicLight {
                    key: 0x1000,
                    entity_light: true,
                    origin: eye,
                    radius: v[0],
                    color: [v[1] as u8, v[2] as u8, v[3] as u8],
                    die: f64::MAX,
                    decay: 0.0,
                }
            })
            .into_iter()
            .collect();
        // own, player or X,Y,Z,SCALE,STRENGTH,FROMX,FROMY,FROMZ|...
        let flashes: Vec<GunFlash> = arg(&args, "--shot")
            .iter()
            .flat_map(|f| f.split('|'))
            .map(|flash| {
                let of_gun = |number, from| GunFlash {
                    at: from,
                    gun: (number, opt("--barrel", 0.0) as u8),
                    from,
                    scale: opt("--flash-size", 0.4),
                    strength: 1.0,
                };
                if flash == "own" {
                    return of_gun(0, eye);
                }
                if let ("player", Some((_, n))) = (flash, &player) {
                    return of_gun(40, Vec3::new(n[0], n[1], n[2]));
                }
                let v: Vec<f32> = flash
                    .split(',')
                    .map(|v| v.parse().expect("number"))
                    .collect();
                GunFlash {
                    gun: (u16::MAX, 0),
                    at: Vec3::new(v[0], v[1], v[2]),
                    scale: v[3],
                    strength: v[4],
                    from: Vec3::new(v[5], v[6], v[7]),
                }
            })
            .collect();
        let numbers = |name| {
            let lists = arg(&args, name).into_iter().flat_map(|l| l.split('|'));
            lists.map(|l| {
                let numbers = l.split(',').map(|v| v.parse::<f32>().expect("number"));
                numbers.collect::<Vec<f32>>()
            })
        };
        // X,Y,Z,RADIUS,R,G,B|...: lights of the engine
        let mut lights = DLightPool::default();
        for v in numbers("--light") {
            lights.add_light(DynamicLight {
                key: 0,
                entity_light: false,
                origin: Vec3::new(v[0], v[1], v[2]),
                radius: v[3],
                color: [v[4] as u8, v[5] as u8, v[6] as u8],
                die: f64::MAX,
                decay: 0.0,
            });
        }
        let posed = player.as_ref().map(|(models, pose)| {
            let mut pose = pose.clone();
            (pose[5], pose[8]) = (legs[0], legs[1]);
            let mut out = still_player(*models, &pose);
            // R,G,B,AMOUNT: a glow shell for `--player`
            if let Some(v) = numbers("--shell").next() {
                out.renderfx = 19;
                out.rendercolor = [v[0] as u8, v[1] as u8, v[2] as u8];
                out.renderamt = v[3] as u8;
            }
            out
        });
        // X,Y,Z,PITCH,YAW,OWN|...: flashlights
        let glows: Vec<Glow> = numbers("--torch")
            .map(|v| {
                let (way, ..) = angle_vectors(Vec3::new(v[3], v[4], 0.0));
                flashlight(Vec3::new(v[0], v[1], v[2]), way, Vec3::ZERO, v[5] > 0.0)
            })
            // X,Y,Z,LEFT|...: flashbangs, LEFT from 1 when they burst to 0
            .chain(numbers("--flashbang").map(|v| burst_light(Vec3::new(v[0], v[1], v[2]), v[3])))
            // X,Y,Z,RADIUS,R,G,B|...: `TE_ELIGHT`
            .chain(numbers("--elight").map(|v| {
                told_light(&DynamicLight {
                    key: 0,
                    entity_light: true,
                    origin: Vec3::new(v[0], v[1], v[2]),
                    radius: v[3],
                    color: [v[4] as u8, v[5] as u8, v[6] as u8],
                    die: f64::MAX,
                    decay: 0.0,
                })
            }))
            .chain(posed.iter().filter(|e| e.renderfx == 19).map(shell_light))
            .collect();
        // The point of the world behind each pixel.
        let behind = (cam.proj_matrix(w as f32, h as f32, settings.fov_deg, settings.aspect_mode)
            * cam.view_matrix())
        .inverse();
        let decals: Vec<DecalSpawn> = arg(&args, "--decal")
            .filter(|_| !std::mem::replace(&mut decals_placed, true))
            .into_iter()
            .flat_map(|list| list.split('/'))
            .map(|decal| {
                let mut parts = decal.split(',');
                let name = parts.next().expect("decal name");
                let at: Vec<f32> = parts.map(|v| v.parse().expect("number")).collect();
                let origin = if let [x, y, z] = at[..] {
                    Vec3::new(x, y, z)
                } else {
                    let x = at[0] / w as f32 * 2.0 - 1.0;
                    let y = 1.0 - at[1] / h as f32 * 2.0;
                    let to = eye + (behind.project_point3(Vec3::new(x, y, 0.5)) - eye) * 1000.0;
                    let to = eye + (to - eye).clamp_length_max(4096.0);
                    collision.trace_world(eye, to, Hull::Point).end_pos
                };
                println!("{name} at {origin}");
                DecalSpawn {
                    origin,
                    decal_name: name.into(),
                    half_size: 8.0,
                    permanent: false,
                    player_spray: None,
                    entity_index: 0,
                    model_index: 0,
                }
            })
            .collect();
        let view_angles = Vec3::new(pitch, yaw, 0.0);
        let mut rain = weather.map(|(kind, seconds, first_sprite)| {
            let mut rain = Rain {
                map: &map,
                collision: &collision,
                kind,
                first_sprite,
                eye,
                view_angles,
                fov: settings.fov_deg,
                aspect: w as f32 / h as f32,
                leaves: map.decompress_pvs(map.find_leaf(eye)),
                weather: Weather::default(),
                rng: FxRandom::new(1),
                frame: 0,
            };
            for _ in 0..(seconds * 100.0) as u32 {
                rain.step();
            }
            rain.print_counts();
            rain
        });
        if let Some(entities) = &entities {
            let shadows = shadow
                .iter()
                .zip(&posed)
                .filter_map(|((model, sprite), player)| {
                    ground_shadow(model, player, &collision, *sprite)
                })
                .collect();
            renderer.set_entity_scene(Some(SceneFrame {
                time: settings.time_sec,
                view: ViewBasis::from_angles(eye, Vec3::new(pitch, yaw, 0.0)),
                entities: entities.iter().cloned().chain(posed).collect(),
                shadows,
                quads: rain.as_ref().map_or_else(Vec::new, Rain::quads),
            }));
        }
        // X,Y,Z,X,Y,Z,WIDTH,R,G,B|...: laser beams
        let lasers = numbers("--laser").map(|v| FxBeam {
            tex: FxTex::Model(laser),
            ..FxBeam::flat(
                Vec3::new(v[0], v[1], v[2]),
                Vec3::new(v[3], v[4], v[5]),
                v[6],
                [v[7] / 255.0, v[8] / 255.0, v[9] / 255.0, 1.0],
                true,
            )
        });
        let streaks: Vec<FxBeam> = arg(&args, "--streak")
            .into_iter()
            .flat_map(|list| list.split('/'))
            .map(|streak| {
                let v: Vec<f32> = streak
                    .split(',')
                    .map(|v| v.parse().expect("number"))
                    .collect();
                FxBeam {
                    tex: FxTex::Dot,
                    color: [0.0, 0.0, 0.0, 1.0],
                    ..FxBeam::flat(
                        Vec3::new(v[0], v[1], v[2]),
                        Vec3::new(v[3], v[4], v[5]),
                        1.0,
                        [1.0, 167.0 / 255.0, 17.0 / 255.0, 1.0],
                        true,
                    )
                }
            })
            .chain(lasers)
            .collect();
        let mut scene = SceneDynamicData {
            lights: lights.pack_uniform(eye),
            vfs: Some(&vfs),
            beams: &streaks,
            decals: &decals,
            viewmodel,
            elights: &elights,
            flashes: &flashes,
            glows: &glows,
            hidden_glows: &[],
            ..SceneDynamicData::default()
        };
        if hud || settings.fog != PictureFog::default() {
            // The first frame publishes the gamma settings the HUD sheets are made with, and it finds
            // the fog of the water.
            renderer
                .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
                .expect("frame");
            scene.decals = &[];
        }
        let (textures, jobs) = if hud {
            let (dialog, cvars) = (arg(&args, "--dialog"), arg(&args, "--cvars"));
            let cvars = cvars.unwrap_or_default();
            spawn_hud(&vfs, [w, h], eye, yaw, &scene_def, dialog, cvars)
        } else {
            Default::default()
        };
        #[cfg(feature = "rtx")]
        if let Some(level) = arg(&args, "--rtx") {
            // `RUST_LOG=cs_client=debug` tells how strong the lamps are.
            renderer.set_traced_light(level.parse().expect("--rtx 1 to 4"));
            renderer.show_only_light(args.iter().any(|a| a == "--plain"));
            renderer.show_only_paint(args.iter().any(|a| a == "--paint"));
            renderer.show_flat_walls(args.iter().any(|a| a == "--flat"));
            let mut waiting = true;
            while waiting {
                renderer
                    .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
                    .expect("frame");
                waiting = renderer.traced_light_is_preparing();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // Eight shots at ten a second, in pictures of a sixtieth.
            if let Some(dir) = arg(&args, "--burst") {
                let turn = opt("--turn", 0.0);
                let bursts: Vec<Vec<GunFlash>> = (-60..66i32)
                    .map(|i| {
                        let age = (i % 6) as f32 / 60.0 / 0.045;
                        let lit = (0..48).contains(&i) && age < 1.0;
                        let strength = (1.0 - age).powi(2);
                        let fade = |f: &GunFlash| GunFlash {
                            strength: f.strength * strength,
                            ..*f
                        };
                        flashes.iter().filter(|_| lit).map(fade).collect()
                    })
                    .collect();
                for (i, lit) in (-60..66i32).zip(&bursts) {
                    scene.flashes = lit;
                    let mut cam = cam.clone();
                    cam.yaw_deg += turn * i.max(0) as f32;
                    settings.time_sec = opt("--time", 1.0) + i as f32 / 60.0;
                    if let Some(gun) = &mut scene.viewmodel {
                        gun.transform =
                            cs_client::render::mdl_renderer::viewmodel_transform_with_angles(
                                cam.position - Vec3::Z * opt("--vmdrop", 1.0),
                                cam.yaw_deg,
                                cam.pitch_deg,
                                0.0,
                                Vec3::ZERO,
                                mirrored,
                            );
                    }
                    renderer
                        .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
                        .expect("frame");
                    if i >= -1 {
                        let (w, h, rgba) = renderer.readback_offscreen_rgba().expect("readback");
                        let picture = image::RgbaImage::from_raw(w, h, rgba).expect("size");
                        picture
                            .save(format!("{dir}/b{:02}.png", i + 1))
                            .expect("save");
                    }
                }
                return image::RgbImage::new(1, 1);
            }
            // `--fight COUNT --fight-out DIR`: ten seconds of so many who shoot, at 60 pictures a
            // second, while the eye turns and the explosions of `--fire` go off by turns.
            let fighters = opt("--fight", 0.0) as usize;
            if fighters > 0 {
                film_fight(
                    &mut renderer,
                    (&cam, &mut settings),
                    &vfs,
                    &collision,
                    (fighters, opt("--fight-frames", 600.0) as u32),
                    entities.as_deref().unwrap_or_default(),
                    arg(&args, "--fight-out").expect("--fight-out DIR"),
                );
                return image::RgbImage::new(1, 1);
            }
            if let Some(from) = arg(&args, "--fly") {
                let v: Vec<f32> = from
                    .split(',')
                    .map(|v| v.parse().expect("number"))
                    .collect();
                let count = opt("--fly-frames", 60.0) as u32;
                let walk = arg(&args, "--walk").map(|walk| {
                    let v: Vec<f32> = walk
                        .split(',')
                        .map(|v| v.parse().expect("number"))
                        .collect();
                    Vec3::new(v[0], v[1], v[2])
                });
                for i in 0..count {
                    let left = 1.0 - (i + 1) as f32 / count as f32;
                    let mut cam = cam.clone();
                    cam.position += (Vec3::new(v[0], v[1], v[2]) - eye) * left;
                    cam.pitch_deg += (v[3] - pitch) * left;
                    cam.yaw_deg += (v[4] - yaw) * left;
                    settings.time_sec = opt("--time", 1.0) + i as f32 / 60.0;
                    if let (Some(walk), Some((models, numbers))) = (walk, &player) {
                        let mut walker = still_player(*models, numbers);
                        walker.origin -= walk * left;
                        if let Some((_, frame)) = &mut walker.gait
                            && walk != Vec3::ZERO
                        {
                            *frame = (*frame + i as f32 * 4.0) % 256.0;
                        }
                        renderer.set_entity_scene(Some(SceneFrame {
                            time: settings.time_sec,
                            view: ViewBasis::from_angles(
                                cam.position,
                                Vec3::new(cam.pitch_deg, cam.yaw_deg, 0.0),
                            ),
                            entities: entities.iter().flatten().cloned().chain([walker]).collect(),
                            shadows: Vec::new(),
                            quads: Vec::new(),
                        }));
                    }
                    if let Some(gun) = &mut scene.viewmodel {
                        gun.transform =
                            cs_client::render::mdl_renderer::viewmodel_transform_with_angles(
                                cam.position - Vec3::Z * opt("--vmdrop", 1.0),
                                cam.yaw_deg,
                                cam.pitch_deg,
                                0.0,
                                Vec3::ZERO,
                                mirrored,
                            );
                    }
                    renderer
                        .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
                        .expect("frame");
                    if let Some(dir) = arg(&args, "--fly-out")
                        && i + 10 >= count
                    {
                        let (w, h, rgba) = renderer.readback_offscreen_rgba().expect("readback");
                        let picture = image::RgbaImage::from_raw(w, h, rgba).expect("size");
                        picture
                            .save(format!("{dir}/fly{}.png", i + 10 - count))
                            .expect("save");
                    }
                }
            }
        }
        renderer
            .render_frame(&cam, &settings, &scene, textures, &jobs, 1.0, None)
            .expect("frame");
        if frames > 0 {
            scene.decals = &[];
            let (mut stepped, mut chosen) = (Vec::new(), Vec::new());
            // With weather every second picture is drawn without it: whatever else the machine
            // does weighs on both.
            let mut times = [(); 2].map(|()| (Vec::new(), Vec::new()));
            let ms = |since: std::time::Instant| since.elapsed().as_secs_f64() * 1000.0;
            for _ in 0..frames {
                if arg(&args, "--tour")
                    .or(arg(&args, "--tour-clear"))
                    .is_some()
                {
                    // The eye gets used to the light of the place.
                    settings.time_sec += 0.05;
                }
                for (cpu, all) in &mut times[usize::from(rain.is_none())..] {
                    if let Some(rain) = &mut rain {
                        let mut quads = Vec::new();
                        if chosen.len() == cpu.len() {
                            let start = std::time::Instant::now();
                            rain.step();
                            stepped.push(ms(start));
                            let start = std::time::Instant::now();
                            quads = rain.quads();
                            chosen.push(ms(start));
                        }
                        renderer.set_entity_scene(Some(SceneFrame {
                            time: settings.time_sec,
                            view: ViewBasis::from_angles(eye, view_angles),
                            entities: entities.iter().flatten().cloned().collect(),
                            shadows: Vec::new(),
                            quads,
                        }));
                    }
                    let start = std::time::Instant::now();
                    renderer
                        .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
                        .expect("frame");
                    cpu.push(ms(start));
                    renderer
                        .device
                        .poll(wgpu::PollType::wait_indefinitely())
                        .expect("GPU");
                    all.push(ms(start));
                }
            }
            let mut slow = times[1].1.clone();
            slow.sort_by(f64::total_cmp);
            let slowest = slow[slow.len() - 1];
            let slow = slow[(slow.len() * 99 / 100).min(slow.len() - 1)];
            let [wet, dry] = times.map(|(mut cpu, mut all)| {
                (!cpu.is_empty()).then(|| (median(&mut cpu), median(&mut all)))
            });
            let stats = renderer.last_frame_stats();
            let (cpu, all) = dry.expect("frames");
            println!(
                "{frames} frames: {cpu:.3} ms to submit, {all:.3} ms with the GPU (medians), \
                 slowest 1 % {slow:.3}, slowest {slowest:.3}, {} draws, {} kB up",
                stats.draw_calls,
                stats.bytes_uploaded / 1024
            );
            if let Some((wet_cpu, wet_all)) = wet {
                let (step, choose) = (median(&mut stepped), median(&mut chosen));
                println!(
                    "weather: {step:.3} ms to move, {choose:.3} ms to choose, {:.3} ms more to submit, \
                     {:.3} ms more with the GPU; {:.3} ms in all",
                    wet_cpu - cpu,
                    wet_all - all,
                    step + choose + wet_all - all
                );
            }
        }
        let (w, h, rgba) = renderer.readback_offscreen_rgba().expect("readback");
        #[allow(unused_mut)]
        let mut picture =
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba).expect("size"))
                .to_rgb8();
        #[cfg(feature = "rtx")]
        if args.iter().any(|a| a == "--crosses") {
            let see = cam.proj_matrix(w as f32, h as f32, settings.fov_deg, settings.aspect_mode)
                * cam.view_matrix();
            for at in renderer.traced_lamps() {
                println!("light at {at}");
                let on = see * at.extend(1.0);
                if on.w > 0.0 {
                    let x = (on.x / on.w * 0.5 + 0.5) * w as f32;
                    let y = (0.5 - on.y / on.w * 0.5) * h as f32;
                    for i in -9..=9 {
                        for (px, py) in [(x as i32 + i, y as i32), (x as i32, y as i32 + i)] {
                            if (0..w as i32).contains(&px) && (0..h as i32).contains(&py) {
                                picture.put_pixel(px as u32, py as u32, image::Rgb([0, 255, 0]));
                            }
                        }
                    }
                }
            }
        }
        picture
    };

    if let Some(dir) = arg(&args, "--tour-clear") {
        for (i, (kind, eye, pitch, yaw)) in before_clear.iter().enumerate() {
            shoot(*eye, *pitch, *yaw, player_legs)
                .save(format!("{dir}/{i:02}.png"))
                .expect("save");
            println!(
                "clear {i}: {kind} | {} {} {} {pitch} {yaw}",
                eye.x, eye.y, eye.z
            );
        }
        return;
    }
    if let Some(dir) = arg(&args, "--tour") {
        for (i, eye) in places(&map, &collision, opt("--tour-places", 24.0) as usize)
            .into_iter()
            .enumerate()
        {
            for side in 0..4 {
                let yaw = side as f32 * 90.0 + 20.0;
                shoot(eye, 0.0, yaw, player_legs)
                    .save(format!("{dir}/{i:02}-{side}.png"))
                    .expect("save");
            }
            println!("place {i}: {} {} {}", eye.x, eye.y, eye.z);
        }
        return;
    }
    let mut legs = player_legs;
    let (mut eye, mut pitch, mut yaw) = (Vec3::new(num(1), num(2), num(3)), num(4), num(5));
    if args.iter().any(|a| a == "--search") {
        let reference = reference.as_ref().expect("--search needs --ref");
        let mut best = -1.0;
        for s in &map.spawns {
            // An entity on the floor of a spawn point: try the heights a drop can end at.
            for dz in [17.0, 17.03125, 16.0, 16.03125, 18.0, 18.03125, 1.03125, 0.0] {
                let e = s.position + Vec3::new(0.0, 0.0, dz) + Vec3::splat(opt("--eps", 0.0));
                let img = shoot(e, 0.0, s.yaw_deg, legs);
                let near: f32 = AREAS[..3]
                    .iter()
                    .map(|a| compare(reference, &img, (a.1, a.2, a.3, a.4)).0)
                    .sum();
                if near > best {
                    best = near;
                    (eye, pitch, yaw) = (e, 0.0, s.yaw_deg);
                    println!("{eye} yaw {yaw}: {near:.1}");
                }
            }
        }
    }
    if args.iter().any(|a| a == "--refine") {
        // Coordinate descent, 4 units and degrees down to 1/64.
        let reference = reference.as_ref().expect("--refine needs --ref");
        let near: Vec<_> = arg(&args, "--near").map_or_else(
            || AREAS[..3].iter().map(|a| (a.1, a.2, a.3, a.4)).collect(),
            |list| list.split('/').map(rectangle).collect(),
        );
        let mut score = |v: [f32; 5]| -> f32 {
            let img = shoot(Vec3::new(v[0], v[1], v[2]), v[3], v[4], legs);
            near.iter()
                .map(|&area| compare(reference, &img, area).3)
                .sum()
        };
        let axes: &[usize] = if args.iter().any(|a| a == "--turn") {
            &[4, 3, 2, 0, 1]
        } else {
            &[2, 0, 1]
        };
        let mut view = [eye.x, eye.y, eye.z, pitch, yaw];
        let mut best = score(view);
        let mut step = 4.0;
        while step >= 1.0 / 64.0 {
            let mut moved = false;
            for &axis in axes {
                for by in [step, -step] {
                    let mut to = view;
                    to[axis] += by;
                    let s = score(to);
                    if s < best {
                        (best, view, moved) = (s, to, true);
                    }
                }
            }
            if !moved {
                step *= 0.5;
            }
        }
        let [x, y, z, up, turn] = view;
        (eye, pitch, yaw) = (Vec3::new(x, y, z), up, turn);
        let mean = best / near.len() as f32;
        println!("refined {eye} angles {pitch} {yaw}: mean difference {mean:.3}");
    }
    if let Some(area) = arg(&args, "--fit") {
        let reference = reference.as_ref().expect("--fit needs --ref");
        let area = rectangle(area);
        let mut score = |legs| compare(reference, &shoot(eye, pitch, yaw, legs), area).3;
        let mut best = score(legs);
        for step in [[8.0, 8.0], [2.0, 4.0], [0.5, 1.0], [0.1, 0.25]] {
            let mut moved = true;
            while moved {
                moved = false;
                for by in [
                    [step[0], 0.0],
                    [-step[0], 0.0],
                    [0.0, step[1]],
                    [0.0, -step[1]],
                ] {
                    let to = [legs[0] + by[0], legs[1] + by[1]];
                    let s = score(to);
                    if s < best {
                        (best, legs, moved) = (s, to, true);
                    }
                }
            }
        }
        println!(
            "legs turned to {} at frame {}: mean difference {best:.3}",
            legs[0], legs[1]
        );
    }
    let img = shoot(eye, pitch, yaw, legs);
    if let Some(reference) = &reference {
        for (name, x0, y0, x1, y1) in AREAS {
            let (e, n, s, m) = compare(reference, &img, (x0, y0, x1, y1));
            println!("{name:10} exact {e:5.1}% within 3 {n:5.1}% signed {s:+.3} mean {m:.2}");
        }
    }
    if let Some(out) = arg(&args, "--out") {
        img.save(out).expect("save");
    }
}
