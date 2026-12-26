//! What of the HUD takes the colour of `cl_hud_color`, and what keeps its own.

use std::collections::{BTreeMap, HashSet};

use cs_clientcore::cz_hud::BotProgress;
use cs_clientcore::hud::{
    BarState, CurrentWeapon, DeathNotice, HudState, HudTextEntry, HudTextSource, ScenarioIcon,
    StatusIcon, WeaponInfo,
};

use super::*;

/// A sprite of version 2 whose frames are flat and grey.
pub(super) fn flat_sprite(size: i32, frames: i32) -> Vec<u8> {
    let mut b = b"IDSP".to_vec();
    for v in [2i32, 0, 1] {
        b.extend(v.to_le_bytes());
    }
    b.extend(1f32.to_le_bytes());
    for v in [size, size, frames] {
        b.extend(v.to_le_bytes());
    }
    b.extend([0u8; 8]);
    b.extend(256u16.to_le_bytes());
    b.extend((0..=255u8).flat_map(|i| [i; 3]));
    for _ in 0..frames {
        for v in [0i32, 0, 0, size, size] {
            b.extend(v.to_le_bytes());
        }
        b.extend(vec![200u8; (size * size) as usize]);
    }
    b
}

const BOT_BAR: &str = r#""Resource/UI/CSProgressBar.res" {
"CSProgressBar" { "ControlName" "Frame" "fieldName" "CSProgressBar" "wide" "300" "tall" "100" }
"TitleLabel" { "ControlName" "Label" "fieldName" "TitleLabel" "xpos" "10" "ypos" "8" "wide" "280" "tall" "20" }
"TextLabel" { "ControlName" "Label" "fieldName" "TextLabel" "xpos" "10" "ypos" "30" "wide" "280" "tall" "20" }
"ProgressBarBorder" { "ControlName" "Panel" "fieldName" "ProgressBarBorder" "xpos" "9" "ypos" "59" "wide" "282" "tall" "22" }
"ProgressBar" { "ControlName" "Panel" "fieldName" "ProgressBar" "xpos" "10" "ypos" "60" "wide" "0" "tall" "20" }
"ProgressBarSizer" { "ControlName" "Panel" "fieldName" "ProgressBarSizer" "xpos" "10" "ypos" "60" "wide" "280" "tall" "20" }
}"#;

/// Sprites with a place for everything the HUD draws.
pub(super) fn sprites(ctx: &egui::Context) -> HudSprites {
    let names = [
        "cross",
        "suit_empty",
        "suit_full",
        "suithelmet_empty",
        "suithelmet_full",
        "stopwatch",
        "dollar",
        "plus",
        "minus",
        "bucket1",
        "bucket2",
        "bucket3",
        "bucket4",
        "bucket5",
        "selection",
        "flash_empty",
        "flash_full",
        "flash_beam",
        "dmg_bio",
        "dmg_poison",
        "dmg_chem",
        "d_ak47",
        "d_headshot",
        "d_skull",
        "c4",
        "buyzone",
        "defuser",
        "bombticking",
        "item_healthkit",
    ];
    let digits = (0..10).map(|i| format!("number_{i}"));
    let rows: Vec<String> = names
        .iter()
        .map(|name| name.to_string())
        .chain(digits)
        .map(|name| format!("{name} 640 sheet 0 0 20 25"))
        .collect();
    let hud = format!("{}\n{}\n", rows.len(), rows.join("\n"));
    let weapon =
        "3\nweapon 640 sheet 0 0 60 45\nweapon_s 640 sheet 0 0 60 45\nammo 640 sheet 0 0 24 24\n";
    let mut files = vec![
        ("sprites/hud.txt".to_string(), hud.into_bytes()),
        ("sprites/sheet.spr".to_string(), flat_sprite(64, 1)),
        ("sprites/640_pain.spr".to_string(), flat_sprite(32, 4)),
        ("sprites/640_train.spr".to_string(), flat_sprite(32, 5)),
        ("resource/UI/CSProgressBar.res".to_string(), BOT_BAR.into()),
    ];
    for name in ["usp", "ak47", "awp"] {
        files.push((format!("sprites/weapon_{name}.txt"), weapon.into()));
    }
    HudSprites::load(ctx, &Vfs::from_memory(files))
}

/// Everything at once. `hurt` is the player for whom the red signs are on.
fn state(hurt: bool) -> (HudState, HudAnimState) {
    let mut hud = HudState {
        health: if hurt { 12 } else { 87 },
        health_told: true,
        armor: 40,
        armor_told: true,
        money: 4750,
        money_change: if hurt { -2500 } else { 300 },
        money_flash: true,
        timer_visible: true,
        flashlight_on: true,
        flash_battery: if hurt { 10 } else { 80 },
        train_speed: 2,
        current_weapon: Some(CurrentWeapon {
            is_active: true,
            weapon_id: 28,
            clip: 25,
        }),
        scenario: Some(ScenarioIcon {
            sprite: "bombticking".into(),
            alpha: 180,
            flash: None,
        }),
        bot_progress: Some(BotProgress {
            title: "Bots".into(),
            text: "three".into(),
            percent: 50,
        }),
        bar: Some(BarState {
            duration: 10,
            start_percent: 0,
            started_at: 98.0,
        }),
        ..HudState::default()
    };
    for (id, name, slot, ammo) in [(16, "usp", 1, 6), (28, "ak47", 0, 2), (18, "awp", 0, 5)] {
        let info = WeaponInfo {
            name: format!("weapon_{name}"),
            ammo1_type: ammo,
            ammo1_max: 90,
            ammo2_type: 255,
            ammo2_max: 0,
            slot,
            position: id,
            weapon_id: id,
            flags: 0,
        };
        hud.weapons.insert(id, info);
        hud.clips.insert(id, 0);
        hud.ammo.insert(ammo, if name == "awp" { 0 } else { 45 });
    }
    let icon = |status, color| StatusIcon { status, color };
    hud.status_icons.set("buyzone", icon(1, Some([0, 160, 0])));
    hud.status_icons.set("defuser", icon(1, None));
    let flash = if hurt { 2 } else { 1 };
    hud.status_icons.set("c4", icon(flash, Some([1, 160, 0])));
    hud.status_bar.set_text(0, "1  %h: %i2%%");
    hud.status_bar.set_value(1, 1);
    hud.status_bar.set_value(2, 60);
    hud.hud_texts.push_back(HudTextEntry {
        text: "a hint of the client".into(),
        args: Vec::new(),
        style: 0,
        source: HudTextSource::ClientHint,
        received_at: 98.0,
    });
    let anim = HudAnimState {
        health_fade: 40.0,
        ammo_fade: 60.0,
        money_fade: 3.3,
        money_delta_fade: 1.7,
        timer_panic_color: hurt,
        status_flash_red: true,
        scenario_alpha: 180,
        pain_fades: [0.9, 0.0, 0.7, 0.0],
        hazard_order: vec![0, 1],
        bar: Some((98.0, 108.0)),
        ..HudAnimState::default()
    };
    (hud, anim)
}

/// The colours of what is drawn, in the order it is drawn.
fn drawn(
    ctx: &egui::Context,
    sprites: Option<&HudSprites>,
    hurt: bool,
    set: impl Fn(&mut HudExtrasContext<'_>),
) -> Vec<Color32> {
    let (state, anim) = state(hurt);
    let owned = HashSet::from([16, 18, 28]);
    let mut menu = WeaponMenu::default();
    menu.on_slot(&state, 1 << 16 | 1 << 18 | 1 << 28, 1, 100.0);
    let names = BTreeMap::from([(0u8, "Alpha".to_string()), (1, "Bravo".to_string())]);
    let feed = [DeathNotice {
        killer: 1,
        victim: 2,
        killer_team: 1,
        victim_team: 2,
        headshot: true,
        weapon: "ak47".into(),
        ..Default::default()
    }];
    let pickup = |kind| {
        Some(PickupHistoryEntry {
            kind,
            end_time: 103.0,
        })
    };
    let pickups = [
        pickup(PickupKind::Weapon { weapon_id: 28 }),
        pickup(PickupKind::Weapon { weapon_id: 18 }),
        pickup(PickupKind::Ammo {
            ammo_id: 2,
            amount: 30,
        }),
        pickup(PickupKind::Item {
            classname: "item_healthkit".into(),
        }),
    ];
    let view = HudView {
        hud: &state,
        now: 100.0,
        time_sec: 100.0,
        names: &names,
        owned: &owned,
        feed: &feed,
        chat: &[],
        center: Some("centre"),
        weapon_switch_timer: 0.0,
        alive: true,
        suit: true,
        scoped: false,
        origin: Vec3::ZERO,
        yaw_deg: 0.0,
    };
    let mut extras = HudExtrasContext {
        anim: Some(&anim),
        buckets: Some(&menu),
        pickup_history: &pickups,
        death_times: Some(&[99.0]),
        ..HudExtrasContext::default()
    };
    set(&mut extras);
    let _ = crate::ui::vgui2::fallback_text::take_painted();
    ctx.begin_pass(egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        ..Default::default()
    });
    draw_cs16_hud_with_extras(ctx, sprites, &view, &extras);
    let mut out = ctx.end_pass();
    out.textures_delta.clear();
    let color = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
        egui::Shape::Mesh(mesh) => mesh.vertices[0].color,
        egui::Shape::Rect(r) if r.stroke.width > 0.0 => r.stroke.color,
        egui::Shape::Rect(r) => r.fill,
        egui::Shape::Circle(c) if c.stroke.width > 0.0 => c.stroke.color,
        egui::Shape::Circle(c) => c.fill,
        egui::Shape::LineSegment { stroke, .. } => stroke.color,
        egui::Shape::Path(p) => p.fill,
        other => panic!("{other:?}"),
    };
    out.shapes.iter().map(color).collect()
}

/// Calls `check` with a healthy and a hurt player, each with and without the sprites.
fn cases(check: impl Fn(&dyn Fn(&dyn Fn(&mut HudExtrasContext<'_>)) -> Vec<Color32>, usize)) {
    let ctx = egui::Context::default();
    let sprites = sprites(&ctx);
    for (case, (sprites, hurt)) in [
        (Some(&sprites), false),
        (Some(&sprites), true),
        (None, false),
        (None, true),
    ]
    .into_iter()
    .enumerate()
    {
        check(&|set| drawn(&ctx, sprites, hurt, set), case);
    }
}

fn with_color(value: &str, set: &[(&str, &str)]) -> impl Fn(&mut HudExtrasContext<'_>) {
    let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
    cvars.set("cl_hud_color", value);
    for (cvar, value) in set {
        cvars.set(cvar, *value);
    }
    move |extras| {
        extras.local_team = Some("CT");
        extras.apply_cvars(&cvars);
    }
}

/// The sums are of the HUD before it had `cl_hud_color`.
#[test]
fn without_a_colour_the_hud_is_the_original_one() {
    let sums = [
        0x661f_c364_9572_b73e_u64,
        0x7b2b_7641_1d6b_3c20,
        0xfb6c_3d2f_a545_aa85,
        0xe0e8_8dc1_21f3_0297,
    ];
    cases(|drawn, case| {
        let plain = drawn(&|_| ());
        let bytes = plain.iter().flat_map(|color| color.to_array());
        let sum = bytes.fold(0xcbf2_9ce4_8422_2325, |sum: u64, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
        assert_eq!(sum, sums[case], "{case}: {plain:?}");
        for value in ["0", "13", "-3"] {
            assert!(drawn(&with_color(value, &[])) == plain, "{case} {value}");
        }
    });
}

#[test]
fn a_colour_takes_the_place_of_the_amber_alone() {
    // Amber in any brightness: `RGB_YELLOWISH`, that of the scheme and the name in the crosshair.
    let amber = |c: Color32| {
        let share = f32::from(c.g()) / f32::from(c.r()).max(1.0);
        c.b() == 0 && (0.58..=0.71).contains(&share)
    };
    // The account and its change are on the way from green or red to the colour of the HUD.
    let fading = [5 + 4, 5 + 5, 2, 2];
    let blue = [("cl_hud_color_r", "20"), ("cl_hud_color_b", "240")];
    cases(|drawn, case| {
        let original = drawn(&|_| ());
        assert!(original.iter().filter(|c| amber(**c)).count() > 9);
        for value in ["1", "3", "5", "10", "11", "12"] {
            let colored = drawn(&with_color(value, &blue));
            assert_eq!(colored.len(), original.len());
            let pairs = || original.iter().zip(&colored);
            for (before, after) in pairs().filter(|(before, _)| amber(**before)) {
                assert!(!amber(*after), "{case} {value}: {before:?} {after:?}");
            }
            let others = pairs().filter(|(before, after)| !amber(**before) && before != after);
            assert_eq!(others.count(), fading[case], "{case} {value}");
        }
    });
}
