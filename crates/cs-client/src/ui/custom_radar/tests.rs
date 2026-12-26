use std::collections::{BTreeMap, HashSet};

use cs_assets::bsp::{BspMap, Entity};
use cs_assets::nav::{NavArea, NavAttribute, NavFile};
use cs_assets::scheme::RgbaImageData;
use cs_assets::vgui_scripts::OverviewSpec;
use cs_clientcore::HudState;
use cs_clientcore::hud::{PlayerScore, ScreenFade};
use cs_clientcore::sound::{SoundStart, chan};
use cs_proto48::usermsg::CsUserMsg;
use egui::Shape;
use glam::Vec3;

use super::ink::Letter;
use super::lens::Lens;
use super::marks::{Blip, BlipKind, Mate, beside};
use super::motion::CROSS_SECS;
use super::picture::Made;
use super::places::{MapPlaces, Purpose};
use super::*;
use crate::ui::hud::{HudAnimState, draw_cs16_hud_with_extras};
use crate::ui::hud_extras::OverviewMapTex;
use crate::view::PlayerPose;

const SETTINGS: RadarSettings = RadarSettings {
    zoom: 0.5,
    dynamic: false,
    centered: true,
    rotate: true,
    icon_min: 0.6,
    square: false,
    square_with_scoreboard: true,
    size: 1.0,
    place: Vec2::ZERO,
    alpha: 1.0,
    ground_alpha: 0.85,
    map_alpha: 1.0,
    edge_alpha: 1.0,
    icon: 1.0,
    cone_alpha: 1.0,
    north: true,
    noise_alpha: 1.0,
    sites: true,
    place_name: true,
    enemies: true,
    colors: Colors::Each,
};

const ME: Eyes = Eyes {
    number: 1,
    origin: Vec3::ZERO,
    watched: false,
};

fn panel() -> Rect {
    Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(200.0))
}

/// A footstep of `entity` as the movement makes it.
fn step(entity: u16) -> SoundStart {
    SoundStart::by_name(
        "player/pl_step1.wav",
        entity,
        chan::BODY,
        Vec3::ZERO,
        0.5,
        0.8,
        100,
    )
}

fn near(a: Vec2, b: Vec2) {
    assert!((a - b).length() < 0.01, "{a} {b}");
}

fn specs() -> [OverviewSpec; 2] {
    [false, true].map(|rotated| OverviewSpec {
        zoom: 1.5,
        origin: [-223.0, 1097.0, 0.0],
        rotated,
        image: "overviews/x.bmp".into(),
        ..OverviewSpec::parse("")
    })
}

/// The middle and half the sides of an overview picture.
fn lies(spec: &OverviewSpec) -> (glam::Vec2, [f32; 2]) {
    let [x, y, _] = spec.origin;
    (glam::Vec2::new(x, y), picture_half(spec))
}

fn player(team: &str, attrib: u8) -> PlayerScore {
    PlayerScore {
        team: team.into(),
        attrib,
        ..PlayerScore::default()
    }
}

fn send(hud: &mut HudState, decoded: CsUserMsg) {
    let msg = cs_proto48::messages::SvcMessage::UserMsg {
        id: 70,
        name: "x".into(),
        decoded,
    };
    hud.handle(&msg, 0.0);
}

/// Two of each team, one dead of each, and the player with number 1.
fn round(team: &str) -> HudState {
    let mut hud = HudState {
        health_told: true,
        ..HudState::default()
    };
    hud.players.insert(1, player(team, 0));
    for (number, team, attrib) in [
        (2, "CT", 0),
        (3, "CT", 1),
        (4, "CT", 4),
        (5, "TERRORIST", 0),
        (6, "TERRORIST", 1),
        (7, "TERRORIST", 2),
    ] {
        hud.players.insert(number, player(team, attrib));
        let at = Vec3::new(f32::from(number) * 100.0, 0.0, 0.0);
        hud.radar.insert(number, at);
    }
    hud
}

fn with_view<R>(hud: &HudState, now: f64, f: impl FnOnce(&HudView<'_>) -> R) -> R {
    f(&HudView {
        hud,
        now,
        time_sec: 0.0,
        names: &BTreeMap::new(),
        owned: &HashSet::new(),
        feed: &[],
        chat: &[],
        center: None,
        weapon_switch_timer: 0.0,
        alive: true,
        suit: true,
        scoped: false,
        origin: Vec3::ZERO,
        yaw_deg: 0.0,
    })
}

fn shown(hud: &HudState, team: &str, anim: Option<&HudAnimState>, now: f64) -> Vec<Blip> {
    let extras = HudExtrasContext {
        local_team: Some(team),
        local_number: 1,
        anim,
        ..HudExtrasContext::default()
    };
    let mut out = Vec::new();
    with_view(hud, now, |view| {
        let team = Team::of(view, &extras, &SETTINGS);
        blips(view, &extras, &team, |blip| out.push(blip));
    });
    out
}

fn shapes(hud: &HudState, extras: &HudExtrasContext<'_>) -> Vec<Shape> {
    shapes_scoped(hud, extras, false)
}

fn shapes_scoped(hud: &HudState, extras: &HudExtrasContext<'_>, scoped: bool) -> Vec<Shape> {
    let ctx = egui::Context::default();
    ctx.begin_pass(egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        ..Default::default()
    });
    with_view(hud, 1.0, |view| {
        let view = HudView { scoped, ..*view };
        draw_cs16_hud_with_extras(&ctx, None, &view, extras);
    });
    let mut out = ctx.end_pass();
    out.textures_delta.clear();
    out.shapes.into_iter().map(|s| s.shape).collect()
}

#[test]
fn it_turns_with_the_view_or_has_north_up() {
    // Looking west, 1100 units away at zoom 0.5 is half way to the rim.
    let me = Vec3::new(100.0, 50.0, 0.0);
    let ahead = me - Vec3::X * 1100.0;
    let right = me + Vec3::Y * 1100.0;
    let lens = Lens::new(&SETTINGS, panel(), me, 180.0, None);
    near(lens.offset(ahead), Vec2::new(0.0, -50.0));
    near(lens.offset(right), Vec2::new(50.0, 0.0));
    let north_up = RadarSettings {
        rotate: false,
        ..SETTINGS
    };
    let lens = Lens::new(&north_up, panel(), me, 180.0, None);
    near(lens.offset(ahead), Vec2::new(-50.0, 0.0));
    near(lens.offset(right), Vec2::new(0.0, -50.0));
    // Twice the zoom, twice as far from the middle.
    let closer = RadarSettings {
        zoom: 1.0,
        ..SETTINGS
    };
    let lens = Lens::new(&closer, panel(), me, 180.0, None);
    near(lens.offset(ahead), Vec2::new(0.0, -100.0));
}

#[test]
fn the_picture_lies_under_the_dots() {
    for spec in specs() {
        for (me, yaw) in [
            (Vec3::new(-300.0, 900.0, 0.0), 35.0),
            (Vec3::new(1500.0, 2900.0, 0.0), -110.0),
        ] {
            let lens = Lens::new(&SETTINGS, panel(), me, yaw, Some(lies(&spec)));
            for offset in [Vec2::ZERO, Vec2::new(30.0, -70.0), Vec2::new(-55.0, 12.0)] {
                let [x, y] = lens.world(offset);
                near(lens.offset(Vec3::new(x, y, 0.0)), offset);
            }
            let picture = lens.picture(|at| spec.world_to_overview_uv(at));
            assert!(picture.len() > 3);
            for (pos, uv) in picture {
                let there = spec.world_to_overview_uv(lens.world(pos - lens.center));
                for axis in [0, 1] {
                    assert!((there[axis] - uv[axis]).abs() < 1e-3, "{there:?} {uv:?}");
                    assert!((-1e-4..=1.0001).contains(&uv[axis]), "{uv:?}");
                }
            }
        }
        // Far from the map there is nothing to draw.
        let far = Vec3::new(90_000.0, 0.0, 0.0);
        let lens = Lens::new(&SETTINGS, panel(), far, 0.0, Some(lies(&spec)));
        assert!(lens.picture(|at| spec.world_to_overview_uv(at)).is_empty());
    }
}

#[test]
fn far_dots_stay_on_the_rim_in_their_direction() {
    let far = Vec3::new(6000.0, -3000.0, 0.0);
    let round = Lens::new(&SETTINGS, panel(), Vec3::ZERO, 0.0, None);
    let (at, outside) = round.place(far, 5.0);
    let offset = at - round.center;
    assert!(outside);
    assert!((offset.length() - 93.0).abs() < 0.01, "{offset}");
    near(offset.normalized(), round.offset(far).normalized());
    let square = RadarSettings {
        square: true,
        ..SETTINGS
    };
    let square = Lens::new(&square, panel(), Vec3::ZERO, 0.0, None);
    near(
        square.place(far, 5.0).0 - square.center,
        Vec2::new(46.5, -93.0),
    );
    let (at, outside) = square.place(Vec3::new(1100.0, 0.0, 0.0), 5.0);
    assert!(!outside);
    near(at - square.center, Vec2::new(0.0, -50.0));
}

#[test]
fn not_centered_it_stays_on_the_map() {
    let settings = RadarSettings {
        centered: false,
        zoom: 1.0,
        ..SETTINGS
    };
    let [spec, _] = specs();
    // Half the picture is 2048 by 2730 units, the panel shows 1100 to each side.
    let corner = Vec3::new(9000.0, -9000.0, 0.0);
    let lens = Lens::new(&settings, panel(), corner, 0.0, Some(lies(&spec)));
    let middle = lens.middle;
    assert!((middle.x - (-223.0 + 948.0)).abs() < 1.0, "{middle}");
    assert!((middle.y - (1097.0 - 1630.67)).abs() < 1.0, "{middle}");
    let inside = Vec3::new(0.0, 1000.0, 0.0);
    let lens = Lens::new(&settings, panel(), inside, 0.0, Some(lies(&spec)));
    assert_eq!(lens.middle, inside.truncate());
    // A broken overview file.
    let broken = OverviewSpec {
        zoom: f32::NAN,
        origin: [f32::NAN; 3],
        ..spec
    };
    let lens = Lens::new(&settings, panel(), corner, 0.0, Some(lies(&broken)));
    assert_eq!(lens.middle, corner.truncate());
}

#[test]
fn it_shows_what_the_original_radar_shows_and_no_enemy() {
    let mates = |blips: &[Blip]| -> Vec<f32> {
        let mates = blips.iter().filter(|b| matches!(b.kind, BlipKind::Mate(_)));
        mates.map(|b| b.at.x).collect()
    };
    for (team, expected) in [("CT", [200.0, 400.0]), ("TERRORIST", [500.0, 700.0])] {
        let mut hud = round(team);
        let bomb = CsUserMsg::BombDrop {
            origin: Vec3::ONE,
            planted: false,
        };
        send(&mut hud, bomb);
        for hostage_id in [1, 2] {
            let hostage = CsUserMsg::HostagePos {
                flag: 1,
                hostage_id,
                origin: Vec3::ONE,
            };
            send(&mut hud, hostage);
        }
        // Even with an entity in sight for everybody.
        let poses: Vec<_> = (1..=7)
            .map(|number| PlayerPose {
                number,
                origin: hud.radar.get(&number).copied().unwrap_or_default(),
                yaw: 0.0,
                seen: false,
            })
            .collect();
        let mut anim = HudAnimState::default();
        anim.radar.step(&SETTINGS, &hud, ME, &poses, 1.0);
        for anim in [None, Some(&anim)] {
            let blips = shown(&hud, team, anim, 1.0);
            assert_eq!(mates(&blips), expected, "{team}");
            let count = |f: fn(&BlipKind) -> bool| blips.iter().filter(|b| f(&b.kind)).count();
            let (ct, t) = (team == "CT", team == "TERRORIST");
            assert_eq!(
                count(|k| matches!(k, BlipKind::Bomb { .. })),
                usize::from(t)
            );
            assert_eq!(
                count(|k| matches!(k, BlipKind::Hostage)),
                2 * usize::from(ct)
            );
            assert_eq!(count(|k| matches!(k, BlipKind::Cross { .. })), 0);
            let carrier = |b: &&Blip| matches!(b.kind, BlipKind::Mate(Mate { carrier: true, .. }));
            assert_eq!(blips.iter().filter(carrier).count(), usize::from(t));
        }
    }
    // The place of a killed hostage blinks for everybody.
    let mut hud = round("TERRORIST");
    let hostage = CsUserMsg::HostagePos {
        flag: 1,
        hostage_id: 1,
        origin: Vec3::ONE,
    };
    send(&mut hud, hostage);
    send(&mut hud, CsUserMsg::HostageK(1));
    let lit = (0..20)
        .filter(|i| {
            let blips = shown(&hud, "TERRORIST", None, 1.0 + f64::from(*i) * 0.1);
            blips.iter().any(|b| b.kind == BlipKind::KilledHostage)
        })
        .count();
    assert!((5..15).contains(&lit), "{lit}");
}

#[test]
fn a_player_the_server_no_longer_tells_about_is_not_followed() {
    let mut hud = round("CT");
    let told = hud.radar[&2];
    let mut motion = RadarMotion::default();
    let mut now = 1.0;
    let mut walk = |hud: &HudState, from: Vec3, seconds: f64| {
        let start = now;
        while now < start + seconds {
            now += 0.05;
            let pose = PlayerPose {
                number: 2,
                origin: from + Vec3::X * ((now - start) * 250.0) as f32,
                yaw: 30.0,
                seen: false,
            };
            motion.step(&SETTINGS, hud, ME, &[pose], now);
        }
        (motion.tracks[&2].at.x, motion.tracks[&2].yaw)
    };
    // A second behind is what a server that tells every second is.
    let (x, yaw) = walk(&hud, told, 1.5);
    assert!(x > told.x + 300.0 && yaw == Some(30.0), "{x}");
    let (x, yaw) = walk(&hud, told + Vec3::X * 375.0, 2.0);
    assert_eq!((x, yaw), (told.x, None), "silent for too long");
    // The next message brings the dot back.
    let place = told + Vec3::X * 900.0;
    hud.radar.insert(2, place);
    let (x, yaw) = walk(&hud, place, 0.5);
    assert!(x > place.x && yaw == Some(30.0), "{x}");
}

#[test]
fn it_is_gone_when_the_original_radar_is() {
    let hud = round("CT");
    let extras = || HudExtrasContext {
        local_team: Some("CT"),
        local_number: 1,
        custom_radar: Some(SETTINGS),
        ..HudExtrasContext::default()
    };
    let hidden = HudExtrasContext {
        radar_visible: false,
        ..extras()
    };
    let without = shapes(&hud, &hidden);
    assert!(shapes(&hud, &extras()).len() > without.len());
    let mut dead = round("CT");
    dead.players.insert(1, player("CT", 1));
    assert_eq!(shapes(&dead, &extras()), without);
    let no_hud = HudExtrasContext {
        hud_draw: false,
        ..extras()
    };
    let no_hud_without = HudExtrasContext {
        custom_radar: None,
        ..no_hud
    };
    assert_eq!(shapes(&hud, &no_hud), shapes(&hud, &no_hud_without));
    let watching = HudExtrasContext {
        observer_mode: 4,
        ..extras()
    };
    let watching_without = HudExtrasContext {
        observer_mode: 4,
        radar_visible: false,
        ..extras()
    };
    assert_eq!(shapes(&hud, &watching), shapes(&hud, &watching_without));
}

#[test]
fn a_map_without_a_picture_has_a_plain_disc_with_dots() {
    let hud = round("CT");
    let extras = HudExtrasContext {
        local_team: Some("CT"),
        local_number: 1,
        custom_radar: Some(SETTINGS),
        ..HudExtrasContext::default()
    };
    let painted = shapes(&hud, &extras);
    let disc = |s: &Shape| matches!(s, Shape::Circle(c) if c.radius == 108.0);
    assert!(painted.iter().any(disc));
    let corner = Rect::from_min_size(Pos2::ZERO, Vec2::splat(240.0));
    let picture = |s: &Shape| {
        matches!(s, Shape::Mesh(m) if m.texture_id != egui::TextureId::default())
            && corner.contains_rect(s.visual_bounding_rect())
    };
    assert!(!painted.iter().any(picture));
}

#[test]
fn switched_off_the_original_radar_is_what_it_was() {
    let hud = round("CT");
    let painted = |cvars: &CVarRegistry| {
        let mut extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            ..HudExtrasContext::default()
        };
        extras.apply_cvars(cvars);
        shapes(&hud, &extras)
    };
    let plain = HudExtrasContext {
        local_team: Some("CT"),
        local_number: 1,
        ..HudExtrasContext::default()
    };
    let mut cvars = CVarRegistry::new_with_defaults();
    let before = painted(&cvars);
    assert_eq!(before, shapes(&hud, &plain));
    for (name, _, high) in CVARS {
        cvars.set(name, high.to_string());
    }
    assert_eq!(painted(&cvars), before);
    cvars.set("cl_radar_custom", "1");
    assert_ne!(painted(&cvars), before);
}

#[test]
fn the_panel_is_large_and_stays_on_the_screen() {
    let hd = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
    let width = panel_rect(hd, 1.0, Vec2::ZERO).width();
    assert!((290.0..=300.0).contains(&width), "{width}");
    for (w, h) in [
        (1280.0, 800.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (640.0, 480.0),
        (480.0, 640.0),
    ] {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        // It ends above the icons at the left edge, which begin in the middle of the screen.
        assert!(panel_rect(screen, 1.0, Vec2::ZERO).bottom() < h * 0.5 - 100.0);
        for size in [0.5, 1.0, 3.0] {
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.3, 0.8), (1.0, 1.0)] {
                let panel = panel_rect(screen, size, Vec2::new(x, y));
                assert!(screen.contains_rect(panel), "{screen} {size} {panel}");
                assert_eq!(panel.width(), panel.height());
            }
        }
        let right = panel_rect(screen, 1.0, Vec2::ONE);
        // Room for the sign for north and not more.
        let room = screen.max - right.max;
        assert!(room.max_elem() < (h * 0.02).max(10.0), "{screen} {room}");
    }
}

#[test]
fn it_is_faint_over_the_crosshair_and_the_lines_of_a_scope() {
    let hud = round("CT");
    let ground = |x: f32, y: f32, scoped: bool| {
        let settings = RadarSettings {
            place: Vec2::new(x, y),
            ..SETTINGS
        };
        let extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            custom_radar: Some(settings),
            ..HudExtrasContext::default()
        };
        let mut discs = shapes_scoped(&hud, &extras, scoped).into_iter();
        discs.find_map(|s| match s {
            Shape::Circle(c) if c.radius == 108.0 => Some(c.fill.a()),
            _ => None,
        })
    };
    let corner = ground(0.0, 0.0, false);
    let faint = ground(0.5, 0.5, false);
    assert!(faint > Some(0) && faint < corner.map(|a| a / 2));
    assert_eq!(ground(0.5, 0.0, false), corner);
    for (x, y) in [(0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
        assert_eq!(ground(x, y, true), faint);
    }
    assert_eq!(ground(0.0, 0.0, true), corner);
}

#[test]
fn every_setting_can_be_seen_and_has_limits() {
    let hud = round("CT");
    let me = Vec3::new(3000.0, 0.0, 0.0);
    // The player stands in a bomb place, sees an enemy, and one of the team is far away.
    let place = map_with(
        "one",
        &[BOMB_1],
        &[[[2900.0, -300.0, -50.0], [3300.0, 300.0, 50.0]]],
    );
    let known = RadarMap::with(MapPlaces::of(&place, None));
    // One context for all pictures: its fonts take longer than everything else here.
    let ctx = egui::Context::default();
    let white = egui::ColorImage::filled([8, 8], Color32::WHITE);
    let texture = ctx.load_texture("map", white, egui::TextureOptions::LINEAR);
    let map = map_to(1500.0, &ctx, texture);
    let painted = |values: &[(&str, &str)]| {
        let mut cvars = CVarRegistry::new_with_defaults();
        for (name, value) in values {
            assert!(cvars.get(name).is_some(), "{name}");
            cvars.set(name, *value);
        }
        let is_for = |part: &str| values.iter().any(|(name, _)| name.contains(part));
        if is_for("alternate") {
            cvars.execute_script("toggleradarscale");
        }
        let mut anim = HudAnimState::default();
        let settings = RadarSettings::from_cvars(&cvars).unwrap_or(SETTINGS);
        let enemy = PlayerPose {
            number: 5,
            origin: me - Vec3::Y * 200.0,
            yaw: 0.0,
            seen: true,
        };
        let eyes = Eyes { origin: me, ..ME };
        anim.radar.step(&settings, &hud, eyes, &[enemy], 0.9);
        anim.radar.hear(&step(1), Some(1), 0.9);
        let mut extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            anim: Some(&anim),
            overview: Some(&map),
            radar_map: Some(&known),
            scoreboard_open: is_for("scoreboard"),
            ..HudExtrasContext::default()
        };
        extras.apply_cvars(&cvars);
        let mut view = Vec::new();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        });
        with_view(&hud, 1.0, |v| {
            let turned = HudView {
                yaw_deg: 30.0,
                origin: me,
                ..*v
            };
            draw_cs16_hud_with_extras(&ctx, None, &turned, &extras);
        });
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        view.extend(out.shapes.into_iter().map(|s| s.shape));
        view
    };
    let on = ("cl_radar_custom", "1");
    for (name, low, high) in CVARS {
        let at = |value: &str| painted(&[on, (name, value)]);
        let (least, most) = (at(&low.to_string()), at(&high.to_string()));
        assert!(least != most, "{name}");
        // Beyond the limits nothing changes any more.
        let is_switch = [
            "cl_radar_always_centered",
            "cl_radar_rotate",
            "cl_radar_square",
            "cl_radar_square_with_scoreboard",
            "cl_radar_scale_dynamic",
            "cl_radar_north",
            "cl_radar_sites",
            "cl_radar_place_name",
            "cl_radar_enemies",
        ]
        .contains(&name);
        if !is_switch {
            assert!(at(&(low - 5.0).to_string()) == least, "{name}");
            assert!(at(&(high + 5.0).to_string()) == most, "{name}");
        }
        // Switched off none of them does anything.
        let [low, high] = [low, high].map(|v| v.to_string());
        let off = |value: &str| painted(&[(name, value)]);
        assert!(off(&high) == off(&low), "{name}");
    }
}

#[test]
fn dots_glide_between_the_messages() {
    let mut hud = round("CT");
    let mut radar = RadarMotion::default();
    let at = |radar: &RadarMotion| radar.tracks[&2].at.x;
    radar.step(&SETTINGS, &hud, ME, &[], 1.0);
    assert_eq!(at(&radar), 200.0);
    hud.radar.insert(2, Vec3::new(400.0, 0.0, 0.0));
    radar.step(&SETTINGS, &hud, ME, &[], 2.0);
    radar.step(&SETTINGS, &hud, ME, &[], 2.5);
    assert_eq!(at(&radar), 300.0);
    radar.step(&SETTINGS, &hud, ME, &[], 3.5);
    assert_eq!(at(&radar), 400.0);
    // In sight it follows the entity and knows the direction.
    let pose = PlayerPose {
        number: 2,
        origin: Vec3::new(460.0, 0.0, 0.0),
        yaw: 90.0,
        seen: false,
    };
    radar.step(&SETTINGS, &hud, ME, &[pose], 3.52);
    assert!((401.0..459.0).contains(&at(&radar)), "{}", at(&radar));
    radar.step(&SETTINGS, &hud, ME, &[pose], 4.5);
    assert!((at(&radar) - 460.0).abs() < 0.1);
    assert_eq!(radar.tracks[&2].yaw, Some(90.0));
    // Out of sight it does not go back to the old message.
    radar.step(&SETTINGS, &hud, ME, &[], 5.0);
    assert!((at(&radar) - 460.0).abs() < 0.1);
    assert_eq!(radar.tracks[&2].yaw, None);
    // A new place on the other side of the map is no way to walk.
    hud.radar.insert(2, Vec3::new(3000.0, 0.0, 0.0));
    radar.step(&SETTINGS, &hud, ME, &[], 5.1);
    assert_eq!(at(&radar), 3000.0);
}

#[test]
fn a_dead_teammate_leaves_a_cross_for_a_while() {
    let mut hud = round("CT");
    let mut anim = HudAnimState::default();
    anim.radar.step(&SETTINGS, &hud, ME, &[], 1.0);
    hud.players.insert(2, player("CT", 1));
    hud.players.insert(5, player("TERRORIST", 1));
    let mut crosses = |hud: &HudState, now| -> Vec<(f32, f32)> {
        anim.radar.step(&SETTINGS, hud, ME, &[], now);
        shown(hud, "CT", Some(&anim), now)
            .iter()
            .filter_map(|b| match b.kind {
                BlipKind::Cross { left, .. } => Some((b.at.x, left)),
                _ => None,
            })
            .collect()
    };
    assert_eq!(crosses(&hud, 2.0), [(200.0, 1.0)]);
    for quarter in 1..14 {
        crosses(&hud, 2.0 + f64::from(quarter) * 0.25);
    }
    assert_eq!(crosses(&hud, 2.0 + CROSS_SECS / 2.0), [(200.0, 0.5)]);
    // The next life clears it at once.
    let mut next = hud.clone();
    next.hud_resets += 1;
    assert!(crosses(&next, 2.0 + CROSS_SECS / 2.0).is_empty());
    assert!(crosses(&hud, 2.1 + CROSS_SECS).is_empty());
}

#[test]
fn what_it_knew_before_a_pause_is_forgotten() {
    let mut hud = round("CT");
    let mut radar = RadarMotion::default();
    radar.step(&SETTINGS, &hud, ME, &[], 1.0);
    hud.players.insert(2, player("CT", 1));
    radar.step(&SETTINGS, &hud, ME, &[], 60.0);
    assert!(radar.crosses.is_empty());
    assert!(!radar.tracks.contains_key(&2));
}

#[test]
fn without_a_message_a_teammate_in_sight_is_not_shown() {
    let mut hud = round("CT");
    hud.radar.clear();
    let pose = PlayerPose {
        number: 2,
        origin: Vec3::X,
        yaw: 0.0,
        seen: false,
    };
    let mut anim = HudAnimState::default();
    anim.radar.step(&SETTINGS, &hud, ME, &[pose], 1.0);
    assert!(shown(&hud, "CT", Some(&anim), 1.0).is_empty());
}

#[test]
fn what_others_hear_of_the_player_makes_a_ring() {
    let rings = |sound: &SoundStart, maker: Option<u16>| {
        let mut radar = RadarMotion::default();
        radar.hear(sound, maker, 5.0);
        // Grown, not gone.
        radar.rings(5.6).map(|(r, _)| r).collect::<Vec<_>>()
    };
    let reach = rings(&step(1), Some(1));
    assert!(
        reach.len() == 1 && (1240.0..1250.0).contains(&reach[0]),
        "{reach:?}"
    );
    // Of somebody else, of nobody, or with nobody to watch.
    for (entity, maker) in [(2, Some(1)), (0, Some(1)), (1, None), (0, Some(0))] {
        assert!(rings(&step(entity), maker).is_empty(), "{entity} {maker:?}");
    }
    // It stops or alters a sound, only the player hears it, or it is silent.
    let none = [
        SoundStart {
            flags: 1 << 5,
            ..step(1)
        },
        SoundStart {
            flags: 1 << 6,
            ..step(1)
        },
        SoundStart {
            name: Some("player/geiger3.wav".into()),
            ..step(1)
        },
        SoundStart {
            name: None,
            ..step(1)
        },
        SoundStart {
            volume: 0.0,
            ..step(1)
        },
        SoundStart {
            pitch: 0,
            ..step(1)
        },
    ];
    for sound in none {
        assert!(sound.flags == 0 || sound.is_stop() || sound.is_alter());
        assert!(rings(&sound, Some(1)).is_empty(), "{sound:?}");
    }
}

#[test]
fn a_ring_grows_fades_and_goes() {
    let mut radar = RadarMotion::default();
    radar.hear(&step(1), Some(1), 5.0);
    let mut last = (0.0, 1.1);
    for i in 0..85 {
        let rings: Vec<_> = radar.rings(5.0 + f64::from(i) * 0.01).collect();
        let [(radius, left)] = rings[..] else {
            panic!("{rings:?}");
        };
        assert!(radius >= last.0 && left < last.1, "{i} {radius} {left}");
        last = (radius, left);
    }
    assert_eq!(radar.rings(5.86).count(), 0);
    // Shots of a rifle are one ring, a louder one beside them is its own; there is an end to it.
    for i in 0..3 {
        radar.hear(&step(1), Some(1), 6.0 + f64::from(i) * 0.03);
    }
    assert_eq!(radar.rings(6.1).count(), 1);
    let loud = SoundStart {
        attenuation: 0.28,
        ..step(1)
    };
    radar.hear(&loud, Some(1), 6.1);
    assert_eq!(radar.rings(6.15).count(), 2);
    for i in 0..100 {
        let sound = SoundStart {
            attenuation: 0.3 + i as f32 * 0.1,
            ..step(1)
        };
        radar.hear(&sound, Some(1), 6.2);
    }
    assert_eq!(radar.rings(6.25).count(), 8);
}

#[test]
fn no_two_players_of_a_team_have_the_same_color() {
    let mut hud = HudState::default();
    let numbers: Vec<u8> = (1..=17).filter(|n| *n != 3).collect();
    for number in &numbers {
        hud.players.insert(*number, player("CT", 0));
    }
    hud.players.insert(3, player("TERRORIST", 0));
    let colors = |hud: &HudState, colors: Colors, numbers: &[u8]| {
        let extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 4,
            ..HudExtrasContext::default()
        };
        let mut out = Vec::new();
        with_view(hud, 1.0, |view| {
            let settings = RadarSettings { colors, ..SETTINGS };
            let team = Team::of(view, &extras, &settings);
            let mate = |n: u8| team.mate(n, None, 1.0);
            out.extend(numbers.iter().map(|n| (mate(*n).color, mate(*n).letter)));
        });
        out
    };
    let far = |a: Color32, b: Color32| {
        let parts = a.to_array().into_iter().zip(b.to_array());
        parts.map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>() > 90
    };
    let own = colors(&hud, Colors::Each, &numbers);
    for (i, a) in own.iter().enumerate() {
        assert!(a.1.is_none());
        for (j, b) in own.iter().enumerate().skip(i + 1) {
            assert!(far(a.0, b.0), "{i} {j}");
        }
    }
    // The dead keep theirs.
    let mut later = hud.clone();
    later.players.insert(1, player("CT", 1));
    assert_eq!(colors(&later, Colors::Each, &numbers), own);
    // The five of CS2 have letters.
    let letters = colors(&hud, Colors::Letters, &numbers);
    assert!(letters.iter().zip(&own).all(|(a, b)| a.0 == b.0));
    let count = letters.iter().take_while(|c| c.1.is_some()).count();
    assert_eq!((count, letters.iter().flat_map(|c| c.1).count()), (5, 5));
    let team = colors(&hud, Colors::Team, &numbers);
    assert!(team.iter().all(|c| *c == team[0]));

    // With a seventeenth they are not enough: one for the others, and none has the player's.
    hud.players.insert(18, player("CT", 0));
    let others: Vec<u8> = numbers.iter().copied().filter(|n| *n != 4).collect();
    for each in [Colors::Each, Colors::Letters] {
        assert!(
            colors(&hud, each, &others).iter().all(|c| *c == team[0]),
            "{each:?}"
        );
        let me = colors(&hud, each, &[4])[0];
        assert!(me.1.is_none() && far(me.0, team[0].0));
    }
}

#[test]
fn a_teammate_outside_is_on_the_rim() {
    for square in [false, true] {
        let settings = RadarSettings { square, ..SETTINGS };
        let lens = Lens::new(&settings, panel(), Vec3::ZERO, 90.0, None);
        assert_eq!(lens.on_rim(Vec3::new(500.0, 0.0, 0.0)), None);
        let (at, out) = lens.on_rim(Vec3::new(9000.0, 0.0, 50.0)).expect("outside");
        near(at - lens.center, Vec2::new(100.0, 0.0));
        near(out, Vec2::new(1.0, 0.0));
        // The way from the middle and from a point beside it.
        assert_eq!(lens.way_to_rim(Vec2::ZERO, Vec2::new(0.0, -1.0)), 100.0);
        let way = lens.way_to_rim(Vec2::new(60.0, 0.0), Vec2::new(1.0, 0.0));
        assert!((way - 40.0).abs() < 0.01, "{way}");
    }
}

#[test]
fn a_noise_ring_ends_at_the_rim() {
    for square in [false, true] {
        let settings = RadarSettings { square, ..SETTINGS };
        let lens = Lens::new(&settings, panel(), Vec3::ZERO, 90.0, None);
        let points = |radius: f32| {
            let mut ink = Ink::new();
            let rings = std::iter::once((radius, 1.0));
            draw_noises(&mut ink, &lens, lens.center, rings, Color32::WHITE, 1.0);
            let Shape::Mesh(mesh) = ink.into_shape() else {
                panic!("a mesh");
            };
            mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>()
        };
        let inside = lens.units_per_pixel * 50.0;
        assert!(points(inside).len() > 100);
        // As wide as the square is on the diagonal, less than its corners.
        let over = points(lens.units_per_pixel * 120.0);
        assert_eq!(over.is_empty(), !square);
        for at in over {
            assert!(panel().expand(2.0).contains(at), "{at}");
        }
        assert!(points(16_384.0 * 4.0).is_empty());
    }
}

/// A map of one wall with these entities and brush models.
fn map_with(name: &str, entities: &[&[(&str, &str)]], models: &[[[f32; 3]; 2]]) -> BspMap {
    let mut map = crate::view::tests::slab_bsp(5000.0, 5100.0);
    map.name = name.into();
    map.entities = entities
        .iter()
        .map(|pairs| Entity::from_pairs(pairs.iter().copied()))
        .collect();
    for bounds in models {
        let mut model = map.models[0];
        [model.mins, model.maxs] = bounds.map(Vec3::from_array);
        map.models.push(model);
    }
    map
}

/// An overview picture in which the map ends at this `x`.
fn map_to(end: f32, ctx: &egui::Context, texture: egui::TextureHandle) -> OverviewMapTex {
    let [spec, _] = specs();
    let side = 256;
    // East is at the upper edge of this one.
    let [_, v] = spec.world_to_overview_uv([end, 0.0]);
    let alpha = |i: u32| {
        if (i / side) as f32 >= v * side as f32 {
            255
        } else {
            0
        }
    };
    let picture = RgbaImageData {
        width: side,
        height: side,
        rgba: (0..side * side)
            .flat_map(|i| [90, 90, 90, alpha(i)])
            .collect(),
    };
    let made = Made::of(&spec, &picture);
    let map = OverviewMapTex::new(spec, texture);
    map.prepared.set(ctx, made);
    map
}

#[test]
fn the_map_has_a_thin_line_around_it() {
    let hud = round("CT");
    // The line, the picture and the signs, each where it is.
    let meshes = |settings: RadarSettings| {
        let ctx = egui::Context::default();
        let white = egui::ColorImage::filled([8, 8], Color32::WHITE);
        let texture = ctx.load_texture("map", white, egui::TextureOptions::LINEAR);
        let picture = texture.id();
        let map = map_to(100.0, &ctx, texture);
        let extras = HudExtrasContext {
            local_team: Some("CT"),
            overview: Some(&map),
            ..HudExtrasContext::default()
        };
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0))),
            ..Default::default()
        });
        with_view(&hud, 1.0, |view| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            draw(&painter, &settings, view, &extras, None, None);
        });
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let shapes = out.shapes.into_iter().filter_map(|s| match s.shape {
            Shape::Mesh(mesh) => Some((mesh.texture_id == picture, mesh)),
            _ => None,
        });
        shapes.collect::<Vec<_>>()
    };
    let width = |settings: RadarSettings| {
        let meshes = meshes(settings);
        let [(false, line), (true, _), (false, _)] = &meshes[..] else {
            panic!("the line lies under the picture");
        };
        assert!(line.vertices.iter().any(|v| v.color.a() > 90));
        let lens = Lens::new(
            &settings,
            panel_rect(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)),
                settings.size,
                settings.place,
            ),
            Vec3::ZERO,
            90.0,
            None,
        );
        // The straight end of the map crosses the panel, at the right place.
        let end = lens.center.x + lens.offset(Vec3::new(100.0, 0.0, 0.0)).x;
        let bounds = line.calc_bounds();
        let texel = 6144.0 / 1.5 / 256.0 / lens.units_per_pixel;
        assert!(
            (bounds.center().x - end).abs() < texel + 0.1,
            "{bounds} {end}"
        );
        assert!(bounds.height() > lens.half * 1.5);
        for v in &line.vertices {
            assert!(lens.beyond(v.pos - lens.center, -2.0) <= 1.0, "{}", v.pos);
        }
        bounds.width()
    };
    let north = RadarSettings {
        zoom: 0.7,
        rotate: false,
        ..SETTINGS
    };
    for zoom in [0.7, 1.0, 3.0] {
        for square in [false, true] {
            let width = width(RadarSettings {
                zoom,
                square,
                ..north
            });
            // Two pixels with soft ends, one of them under the picture.
            assert!((2.8..3.2).contains(&width), "{zoom}: {width}");
        }
    }
    // It grows with the panel.
    let large = width(RadarSettings { size: 2.0, ..north });
    assert!((4.7..5.3).contains(&large), "{large}");
    let without = meshes(RadarSettings {
        edge_alpha: 0.0,
        ..north
    });
    assert_eq!(without.len(), 2);
}

#[test]
fn a_line_is_cut_at_the_rim() {
    for square in [false, true] {
        let settings = RadarSettings { square, ..SETTINGS };
        let lens = Lens::new(&settings, panel(), Vec3::ZERO, 90.0, None);
        let ends = [-260.0, -100.0, -70.0, 0.0, 30.0, 99.0, 180.0];
        let points = || {
            ends.iter()
                .flat_map(|x| ends.map(|y| Vec2::new(*x, y + 1.0)))
        };
        for from in points() {
            for to in points() {
                let on = |t: f32| lens.beyond(from + (to - from) * t, 0.0);
                let steps = (0..=200).map(|i| i as f32 / 200.0);
                let inside: Vec<f32> = steps.filter(|t| on(*t) <= 1.0).collect();
                let Some((start, end)) = lens.clip(from, to) else {
                    assert!(inside.len() < 2 || from == to, "{from} {to}");
                    continue;
                };
                assert!(on(start) < 1.001 && on(end) < 1.001, "{from} {to}");
                assert!(
                    inside
                        .iter()
                        .all(|t| (start - 0.001..=end + 0.001).contains(t))
                );
            }
        }
    }
}

const BOMB_1: &[(&str, &str)] = &[("classname", "func_bomb_target"), ("model", "*1")];
const BOMB_2: &[(&str, &str)] = &[("classname", "func_bomb_target"), ("model", "*2")];

/// Places of the bomb at x 0 to 200 and 1000 to 1200, and where the counter-terrorists begin.
fn two_places() -> BspMap {
    let spawn = [("classname", "info_player_start"), ("origin", "-900 0 40")];
    map_with(
        "two",
        &[BOMB_1, BOMB_2, &spawn],
        &[
            [[0.0, 0.0, 0.0], [200.0, 300.0, 100.0]],
            [[1000.0, 0.0, 0.0], [1200.0, 300.0, 100.0]],
        ],
    )
}

fn nav(places: &[(&str, [f32; 2])]) -> NavFile {
    let area = |(i, (_, [x, y])): (usize, &(&str, [f32; 2]))| NavArea {
        id: i as u32 + 1,
        attributes: NavAttribute::default(),
        nw_corner: Vec3::new(x - 10.0, y - 10.0, 0.0),
        se_corner: Vec3::new(x + 10.0, y + 10.0, 0.0),
        ne_z: 0.0,
        sw_z: 0.0,
        connections: Default::default(),
        hiding_spots: Vec::new(),
        approach_spots: Vec::new(),
        encounters: Vec::new(),
        place_id: i as u16 + 1,
        ladders_up: Vec::new(),
        ladders_down: Vec::new(),
    };
    NavFile {
        places: places.iter().map(|(name, _)| (*name).into()).collect(),
        areas: places.iter().enumerate().map(area).collect(),
        ..NavFile::default()
    }
}

#[test]
fn a_place_gets_a_letter_only_when_it_is_certain() {
    let map = two_places();
    let letters = |nav: Option<&NavFile>| -> Vec<Option<Letter>> {
        let places = MapPlaces::of(&map, nav);
        places.zones.iter().map(|z| z.letter).collect()
    };
    let (first, second) = ([100.0, 100.0], [1100.0, 100.0]);
    assert_eq!(letters(None), [None, None]);
    let named = nav(&[
        ("BombsiteB", first),
        ("Middle", [600.0, 0.0]),
        ("BombsiteA", second),
    ]);
    assert_eq!(letters(Some(&named)), [Some(Letter::B), Some(Letter::A)]);
    for doubtful in [
        nav(&[("BombsiteA", first)]),
        nav(&[("BombsiteA", first), ("BombsiteB", first)]),
        nav(&[
            ("BombsiteA", first),
            ("BombsiteA", second),
            ("BombsiteB", second),
        ]),
        nav(&[("BombsiteA", [5000.0, 0.0]), ("BombsiteB", second)]),
    ] {
        assert_eq!(letters(Some(&doubtful)), [None, None], "{doubtful:?}");
    }
    // Another map with the name of one of the game.
    let mut other = two_places();
    other.name = "de_dust2".into();
    let places = MapPlaces::of(&other, None);
    assert!(places.zones.iter().all(|z| z.letter.is_none()));
}

#[test]
fn the_places_of_a_map_have_names() {
    let places = MapPlaces::of(&two_places(), None);
    let at = |x: f32, y: f32, z: f32| places.name_at(Vec3::new(x, y, z));
    assert_eq!(at(100.0, 100.0, 36.0), Some("Bombsite"));
    assert_eq!(at(210.0, 100.0, 36.0), Some("Bombsite"), "touching it");
    assert_eq!(at(230.0, 100.0, 36.0), None);
    assert_eq!(at(100.0, 100.0, 400.0), None, "on the roof");
    assert_eq!(at(-950.0, 40.0, 40.0), Some("CT spawn"));
    let named = nav(&[
        ("BombsiteA", [100.0, 100.0]),
        ("BombsiteB", [1100.0, 100.0]),
    ]);
    let places = MapPlaces::of(&two_places(), Some(&named));
    assert_eq!(
        places.name_at(Vec3::new(1100.0, 9.0, 9.0)),
        Some("Bombsite B")
    );
    // A map that tells nothing.
    let places = MapPlaces::of(&map_with("kz_x", &[], &[]), None);
    assert!(places.zones.is_empty() && places.name_at(Vec3::ZERO).is_none());
    // Nonsense of a broken map.
    let broken = map_with(
        "broken",
        &[
            &[("classname", "func_bomb_target"), ("model", "*900")],
            &[("classname", "func_bomb_target"), ("model", "x")],
            &[("classname", "info_bomb_target"), ("origin", "nan 1 2")],
            &[("classname", "info_hostage_rescue"), ("origin", "1 2")],
            &[("classname", "info_hostage_rescue"), ("origin", "1 2 3")],
        ],
        &[],
    );
    let places = MapPlaces::of(&broken, None);
    assert_eq!(places.zones.len(), 1);
    assert_eq!(places.name_at(Vec3::ZERO), Some("Rescue zone"));
}

/// Its outline is cut into short pieces: not into as many as such a size has.
#[test]
fn a_place_larger_than_the_world_costs_no_memory() {
    for size in [1.0e9, f32::MAX, f32::INFINITY, f32::NAN] {
        let map = map_with(
            "huge",
            &[BOMB_1],
            &[[[-size, 0.0, 0.0], [size, 100.0, 50.0]]],
        );
        let places = MapPlaces::of(&map, None);
        let points = places.zones[0].outline.iter().map(Vec::len);
        assert!(points.sum::<usize>() < 5000, "{size}");
    }
}

#[test]
fn an_outline_goes_around_all_parts_of_a_place() {
    // An L of two brushes.
    let map = map_with(
        "l",
        &[BOMB_1, BOMB_2],
        &[
            [[0.0, 0.0, 0.0], [400.0, 100.0, 50.0]],
            [[0.0, 100.0, 0.0], [100.0, 400.0, 50.0]],
        ],
    );
    let places = MapPlaces::of(&map, None);
    let [zone] = &places.zones[..] else {
        panic!("one place: {places:?}");
    };
    let [outline] = &zone.outline[..] else {
        panic!("one line around it: {zone:?}");
    };
    let mut length = 0.0;
    for (i, [at, out]) in outline.iter().enumerate() {
        let inside = |p: glam::Vec2| {
            let within = |w: f32, h: f32| p.x > 0.0 && p.y > 0.0 && p.x < w && p.y < h;
            within(400.0, 100.0) || within(100.0, 400.0)
        };
        assert!((out.length() - 1.0).abs() < 0.01, "{out}");
        assert!(!inside(*at + *out * 20.0), "{at} {out}");
        assert!(inside(*at - *out * 20.0), "{at} {out}");
        let step = at.distance(outline[(i + 1) % outline.len()][0]);
        assert!(step < 60.0, "short pieces: {step}");
        length += step;
    }
    // 1600 around the L, a little less with round corners.
    assert!((1350.0..1600.0).contains(&length), "{length}");
}

#[test]
fn two_letters_never_cover_each_other() {
    for square in [false, true] {
        let settings = RadarSettings { square, ..SETTINGS };
        let lens = Lens::new(&settings, panel(), Vec3::ZERO, 0.0, None);
        let half = 6.0;
        for turn in 0u8..36 {
            let way = Vec2::angled(f32::from(turn) * 0.1745);
            for (near, far) in [(0.0, 0.0), (20.0, 23.0), (91.0, 99.0), (500.0, 501.0)] {
                let [a, b] = [near, far].map(|d| lens.hold(way * d, half));
                let b = beside(&lens, a, b, half);
                assert!((a - b).length() > half * 1.4, "{way} {near} {far}: {a} {b}");
                assert!(lens.beyond(b, half) <= 1.0, "{b}");
            }
        }
        let (a, b) = (Vec2::ZERO, Vec2::new(30.0, 0.0));
        assert_eq!(beside(&lens, a, b, half), b, "far enough");
    }
}

fn seen_pose(number: u8, x: f32, seen: bool) -> PlayerPose {
    PlayerPose {
        number,
        origin: Vec3::new(x, 50.0, 0.0),
        yaw: 0.0,
        seen,
    }
}

/// The marks of enemies: `true` with one to be seen now, and the parts left of the others.
fn enemies(hud: &HudState, anim: &HudAnimState, now: f64) -> Vec<(bool, f32, f32)> {
    let blips = shown(hud, "CT", Some(anim), now);
    let marks = blips.iter().filter_map(|b| match b.kind {
        BlipKind::Enemy => Some((true, 1.0, b.at.x)),
        BlipKind::Lost { left } => Some((false, left, b.at.x)),
        _ => None,
    });
    marks.collect()
}

#[test]
fn an_enemy_is_marked_while_seen_and_then_where_they_were() {
    let hud = round("CT");
    let mut anim = HudAnimState::default();
    let mut step = |poses: &[PlayerPose], now| {
        anim.radar.step(&SETTINGS, &hud, ME, poses, now);
        enemies(&hud, &anim, now)
    };
    assert!(step(&[seen_pose(5, 700.0, false)], 1.0).is_empty());
    assert_eq!(
        step(&[seen_pose(5, 700.0, true)], 1.1),
        [(true, 1.0, 700.0)]
    );
    assert_eq!(
        step(&[seen_pose(5, 720.0, true)], 1.2),
        [(true, 1.0, 720.0)]
    );
    // They go on behind a wall: the client knows where, the radar does not tell.
    let mut last = 1.0;
    for tick in 1u8..99 {
        let now = 1.2 + f64::from(tick) * 0.05;
        let x = 720.0 + f32::from(tick) * 12.0;
        let marks = step(&[seen_pose(5, x, false)], now);
        let &[(false, left, 720.0)] = &marks[..] else {
            panic!("at {now}: {marks:?}");
        };
        assert!(left < last, "fades");
        last = left;
    }
    assert!(step(&[seen_pose(5, 2000.0, false)], 6.3).is_empty());
    // A teammate in the picture is none, and neither is somebody without a team.
    assert!(step(&[seen_pose(2, 100.0, true), seen_pose(20, 1.0, true)], 6.4).is_empty());
}

#[test]
fn a_hidden_enemy_changes_nothing_on_the_radar() {
    let hud = round("CT");
    let mut cvars = CVarRegistry::new_with_defaults();
    cvars.set("cl_radar_custom", "1");
    let drawn = |poses: &[PlayerPose]| {
        let mut anim = HudAnimState::default();
        for now in [0.8, 0.9, 1.0] {
            anim.radar.step(&SETTINGS, &hud, ME, poses, now);
        }
        let mut extras = HudExtrasContext {
            local_team: Some("CT"),
            local_number: 1,
            anim: Some(&anim),
            ..HudExtrasContext::default()
        };
        extras.apply_cvars(&cvars);
        shapes(&hud, &extras)
    };
    let nobody = drawn(&[]);
    assert_eq!(drawn(&[seen_pose(5, 700.0, false)]), nobody);
    assert_ne!(drawn(&[seen_pose(5, 700.0, true)]), nobody);
}

#[test]
fn a_blind_player_sees_no_enemies() {
    let mut hud = round("CT");
    hud.screen_fade = Some(ScreenFade {
        duration: 4096,
        hold_time: 4096,
        flags: 0,
        color: [255; 4],
        started_at: 1.0,
    });
    let mut anim = HudAnimState::default();
    let mut step = |now| {
        let pose = seen_pose(5, 700.0, true);
        anim.radar.step(&SETTINGS, &hud, ME, &[pose], now);
        enemies(&hud, &anim, now).len()
    };
    assert_eq!([step(1.1), step(1.9), step(2.5)], [0, 0, 0]);
    assert_eq!(step(2.95), 1, "nearly over");
}

#[test]
fn an_enemy_who_dies_in_sight_leaves_a_red_cross() {
    let crosses = |unseen: f64| {
        let mut hud = round("CT");
        let mut anim = HudAnimState::default();
        let step = |anim: &mut HudAnimState, hud: &HudState, seen, now| {
            let pose = seen_pose(5, 700.0, seen);
            anim.radar.step(&SETTINGS, hud, ME, &[pose], now);
        };
        step(&mut anim, &hud, true, 1.0);
        step(&mut anim, &hud, false, 1.0 + unseen);
        hud.players.insert(5, player("TERRORIST", 1));
        step(&mut anim, &hud, false, 1.05 + unseen);
        assert!(enemies(&hud, &anim, 1.05 + unseen).is_empty());
        let blips = shown(&hud, "CT", Some(&anim), 1.05 + unseen);
        let cross = |b: &Blip| match b.kind {
            BlipKind::Cross { color, .. } => Some((color, b.at.x)),
            _ => None,
        };
        blips.iter().filter_map(cross).collect::<Vec<_>>()
    };
    assert_eq!(crosses(0.05), [(Color32::from_rgb(255, 25, 25), 700.0)]);
    assert!(crosses(1.0).is_empty(), "nobody saw it");
}

#[test]
fn a_spectator_gets_the_radar_of_the_player_they_watch() {
    // The player here is a dead Terrorist and watches a Counter-Terrorist.
    let mut hud = round("TERRORIST");
    hud.players.insert(1, player("TERRORIST", 1));
    hud.hidden = 1 << 3;
    hud.radar.insert(2, Vec3::new(900.0, 0.0, 0.0));
    let watched = PlayerPose {
        number: 4,
        origin: Vec3::new(50.0, 0.0, 0.0),
        yaw: 90.0,
        seen: false,
    };
    let eyes = Eyes {
        number: 4,
        origin: watched.origin,
        watched: true,
    };
    let bomb = CsUserMsg::BombDrop {
        origin: Vec3::new(10.0, 0.0, 0.0),
        planted: false,
    };
    send(&mut hud, bomb);
    let mut anim = HudAnimState::default();
    let poses = [seen_pose(2, 300.0, false), seen_pose(5, 600.0, false)];
    anim.radar.step(&SETTINGS, &hud, eyes, &poses, 0.9);
    let extras = HudExtrasContext {
        local_team: Some("TERRORIST"),
        local_number: 1,
        anim: Some(&anim),
        watched: Some(watched),
        observer_mode: 4,
        spectator_bars: true,
        custom_radar: Some(SETTINGS),
        ..HudExtrasContext::default()
    };
    let mut marks = Vec::new();
    with_view(&hud, 1.0, |view| {
        let team = Team::of(view, &extras, &SETTINGS);
        blips(view, &extras, &team, |blip| marks.push(blip));
    });
    // Only the teammate in sight: not the bomb, not the Terrorists, whose places the client
    // knows, and not the place it was told before.
    let [mark] = &marks[..] else {
        panic!("{marks:?}");
    };
    assert!(matches!(mark.kind, BlipKind::Mate(_)) && mark.at.x == 300.0);
    // Somebody the server tells about now.
    hud.radar.insert(3, Vec3::ZERO);
    hud.players.insert(3, player("CT", 0));
    hud.radar.insert(2, Vec3::new(910.0, 0.0, 0.0));
    let mut anim = anim.clone();
    anim.radar.step(&SETTINGS, &hud, eyes, &[], 1.0);
    assert_eq!(
        anim.radar.tracks.keys().copied().collect::<Vec<_>>(),
        [2, 3]
    );

    // It is there, under the bar; with the original radar there is none.
    let nothing = HudExtrasContext {
        custom_radar: None,
        ..extras
    };
    let without = shapes(&hud, &nothing);
    let unwatched = HudExtrasContext {
        watched: None,
        ..extras
    };
    assert_eq!(shapes(&hud, &unwatched), without);
    let with = shapes(&hud, &extras);
    assert!(with.len() > without.len());
    let top = |shape: &Shape| shape.visual_bounding_rect().top();
    let added = with.iter().filter(|s| !without.contains(s));
    let added: Vec<f32> = added.map(top).filter(|t| t.is_finite()).collect();
    // The bar ends at 106.7; only the soft shade of the mark for north is over it.
    assert!(
        !added.is_empty() && added.iter().all(|t| *t > 102.0),
        "{added:?}"
    );
    let ground = with.iter().find_map(|shape| match shape {
        Shape::Circle(circle) => Some(top(&Shape::Circle(*circle))),
        _ => None,
    });
    assert!(ground > Some(106.6), "{ground:?}");
    // The dead player does not see it any more, and neither when the picture is black.
    let mut dead = hud.clone();
    dead.players.insert(4, player("CT", 1));
    assert_eq!(shapes(&dead, &extras), shapes(&dead, &nothing));
    hud.screen_fade = Some(ScreenFade {
        duration: 0,
        hold_time: 0,
        flags: 1 | 4,
        color: [0, 0, 0, 255],
        started_at: 0.0,
    });
    let clear = |shape: &Shape| match shape {
        Shape::Mesh(mesh) => mesh.vertices.iter().all(|v| v.color.a() == 0),
        Shape::Circle(circle) => circle.fill.a() == 0 && circle.stroke.color.a() == 0,
        Shape::Noop => true,
        _ => false,
    };
    let black = shapes(&hud, &nothing);
    for shape in shapes(&hud, &extras) {
        assert!(black.contains(&shape) || clear(&shape), "{shape:?}");
    }
}

#[test]
fn the_rings_of_a_spectator_are_those_of_the_player_they_watch() {
    let hud = round("CT");
    let mut radar = RadarMotion::default();
    let watched = Eyes {
        number: 4,
        watched: true,
        ..ME
    };
    radar.step(&SETTINGS, &hud, watched, &[], 1.0);
    radar.hear(&step(1), Some(1), 1.0);
    assert_eq!(radar.rings(1.1).count(), 0, "an own one");
    radar.hear(&step(4), Some(1), 1.0);
    assert_eq!(radar.rings(1.1).count(), 1);
    // The next one watched has made none yet.
    let next = Eyes {
        number: 2,
        ..watched
    };
    radar.step(&SETTINGS, &hud, next, &[], 1.1);
    assert_eq!(radar.rings(1.15).count(), 0);
}

#[test]
fn the_dynamic_zoom_holds_the_teammates() {
    let mut hud = round("CT");
    let settings = RadarSettings {
        dynamic: true,
        zoom: 1.0,
        ..SETTINGS
    };
    let mut radar = RadarMotion::default();
    let mut now = 1.0;
    let mut run = |hud: &HudState, seconds: f64| {
        let end = now + seconds;
        while now < end {
            now += 0.02;
            radar.step(&settings, hud, ME, &[], now);
        }
        radar.zoom.expect("a zoom")
    };
    assert_eq!(run(&hud, 0.1), 1.0, "all are near");
    hud.radar.insert(2, Vec3::new(3000.0, 0.0, 0.0));
    let out = run(&hud, 1.0);
    let zoomed = RadarSettings {
        zoom: out,
        ..settings
    };
    let lens = Lens::new(&zoomed, panel(), Vec3::ZERO, 0.0, None);
    let (_, outside) = lens.place(Vec3::new(3000.0, 0.0, 0.0), 5.0);
    assert!(!outside && out > 0.3, "{out}");
    // Back it goes slowly.
    hud.radar.insert(2, Vec3::new(200.0, 0.0, 0.0));
    let soon = run(&hud, 0.3);
    assert!(soon < out + 0.15, "{out} {soon}");
    assert!(run(&hud, 20.0) > 0.99);
    // Never further than the cvar goes.
    hud.radar.insert(2, Vec3::new(30_000.0, 0.0, 0.0));
    assert!((run(&hud, 3.0) - 0.25).abs() < 0.01);
    radar.step(&SETTINGS, &hud, ME, &[], now + 0.02);
    assert_eq!(radar.zoom, None, "switched off");
}

#[test]
fn the_second_zoom_counts_while_it_is_switched_to() {
    let mut cvars = CVarRegistry::new_with_defaults();
    for (name, value) in [
        ("cl_radar_custom", "1"),
        ("cl_radar_scale", "0.4"),
        ("cl_radar_scale_alternate", "0.9"),
    ] {
        cvars.set(name, value);
    }
    let zoom = |cvars: &CVarRegistry| RadarSettings::from_cvars(cvars).expect("on").zoom;
    assert_eq!(zoom(&cvars), 0.4);
    cvars.execute_script("toggleradarscale");
    assert_eq!(zoom(&cvars), 0.9);
    cvars.execute_script("toggleradarscale");
    assert_eq!(zoom(&cvars), 0.4);
}

/// The files of the original, where there are some.
fn retail() -> Option<cs_vfs::Vfs> {
    let vfs = cs_vfs::Vfs::discover(None, cs_vfs::VfsConfig::default()).ok();
    if vfs.is_none() {
        eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
    }
    vfs
}

#[test]
fn every_map_of_the_game_can_be_read() {
    let Some(vfs) = retail() else {
        return;
    };
    let read = |name: &str| {
        let map = BspMap::load(&vfs, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        MapPlaces::of(&map, None)
    };
    // Bomb places, those with a letter, places to be rescued.
    for (name, bombs, lettered, rescues) in [
        ("de_airstrip", 2, true, 0),
        ("de_aztec", 2, true, 0),
        ("de_cbble", 2, true, 0),
        ("de_chateau", 2, true, 0),
        ("de_dust", 2, true, 0),
        ("de_dust2", 2, true, 0),
        ("de_nuke", 2, true, 0),
        ("de_piranesi", 2, true, 0),
        ("de_torn", 2, true, 0),
        ("de_train", 2, true, 0),
        ("de_inferno", 2, false, 0),
        ("de_vertigo", 2, false, 0),
    ] {
        let places = read(name);
        let of = |purpose| places.zones.iter().filter(move |z| z.purpose == purpose);
        assert_eq!(of(Purpose::Bomb).count(), bombs, "{name}");
        assert_eq!(of(Purpose::Rescue).count(), rescues, "{name}");
        let mut letters: Vec<_> = of(Purpose::Bomb).map(|z| z.letter).collect();
        letters.sort_by_key(|l| *l == Some(Letter::B));
        let wanted = if lettered {
            [Some(Letter::A), Some(Letter::B)]
        } else {
            [None; 2]
        };
        assert_eq!(letters, wanted, "{name}");
    }
    for name in ["cs_office", "cs_italy", "as_oilrig"] {
        let places = read(name);
        assert!(!places.zones.is_empty(), "{name}");
        assert!(
            places.zones.iter().all(|z| z.purpose == Purpose::Rescue),
            "{name}"
        );
    }
}
