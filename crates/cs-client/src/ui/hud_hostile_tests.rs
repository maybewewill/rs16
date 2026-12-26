//! Messages no game sends, shown by the HUD.

use std::collections::{BTreeMap, HashSet};

use cs_clientcore::hud::HudState;
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::decode_cs_usermsg;

use super::*;

const NAMES: &[&str] = &[
    "CurWeapon",
    "Health",
    "Battery",
    "ArmorType",
    "Damage",
    "Money",
    "RoundTime",
    "BlinkAcct",
    "AmmoX",
    "SetFOV",
    "DeathMsg",
    "ScoreInfo",
    "ScoreAttrib",
    "TeamInfo",
    "TeamScore",
    "SayText",
    "TextMsg",
    "StatusIcon",
    "VGUIMenu",
    "ShowMenu",
    "ScreenFade",
    "ScreenShake",
    "NVGToggle",
    "StatusText",
    "StatusValue",
    "Radar",
    "BombDrop",
    "BombPickup",
    "HostagePos",
    "HostageK",
    "BarTime",
    "BarTime2",
    "Scenario",
    "SendAudio",
    "ServerName",
    "MOTD",
    "HideWeapon",
    "ItemStatus",
    "ItemPickup",
    "ResetHUD",
    "InitHUD",
    "ShowTimer",
    "WeaponList",
    "AmmoPickup",
    "WeapPickup",
    "Crosshair",
    "Fog",
    "Flashlight",
    "FlashBat",
    "HudText",
    "HudTextPro",
    "HudTextArgs",
    "Geiger",
    "Train",
    "BotProgress",
    "AllowSpec",
    "SpecHealth",
    "SpecHealth2",
    "GameTitle",
    "Spectator",
    "ForceCam",
    "Location",
    "HealthInfo",
    "Account",
];

const WORDS: &[&str] = &[
    "",
    "%",
    "%s",
    "%n%s2%p",
    "%s9%d%c",
    "\u{e9}",
    "\u{20ac}\u{20ac}",
    "a\u{1f4a3}b",
    "\\r\\w\\y\\R\\",
    "\u{1}\u{2}\u{3}\u{4}",
    "#Cstrike_Chat_CT",
    "#Game_radio",
    "#",
    "\n\n\n",
    "CT",
    "TERRORIST",
    "d_ak47",
    "ak47",
    "weapon_awp",
    "buyzone",
    "bombticking",
    "nan",
    "-1e99",
    "99999999999",
    "1",
];

/// splitmix64.
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn payload(seed: &mut u64) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..1 + random(seed) % 8 {
        match random(seed) % 5 {
            0 => out.push([0, 1, 2, 127, 128, 254, 255][random(seed) as usize % 7]),
            1 => out.push(random(seed) as u8 % 34),
            2 => out.extend(random(seed).to_le_bytes()),
            3 => {
                let word = WORDS[random(seed) as usize % WORDS.len()];
                let times = [1, 1, 1, 2, 40, 300][random(seed) as usize % 6];
                out.extend(word.repeat(times).bytes());
                out.push(0);
            }
            _ => {
                let word = WORDS[random(seed) as usize % WORDS.len()];
                out.extend(word.bytes().chain([0]));
            }
        }
    }
    out
}

#[test]
fn odd_messages_stop_no_hud() {
    let ctx = egui::Context::default();
    let sprites = hud_color_hud_tests::sprites(&ctx);
    let mut hud = HudState::default();
    let mut anim = HudAnimState::default();
    let seed = &mut 77;
    let (mut read, mut now) = (HashSet::new(), 0.0);
    let owned: HashSet<u8> = (0..40).collect();
    for round in 0..6000 {
        let name = NAMES[random(seed) as usize % NAMES.len()];
        let body = payload(seed);
        let Ok(decoded) = decode_cs_usermsg(name, &body) else {
            continue;
        };
        // In the output when it stops.
        println!("{round} {name} {body:?}");
        read.insert(name);
        let msg = SvcMessage::UserMsg {
            id: 70,
            name: name.into(),
            decoded,
        };
        hud.handle(&msg, now);
        now += [0.01, 0.1, 0.7][random(seed) as usize % 3];
        anim.step_with_pose(&hud, now, Vec3::ZERO, Vec3::ZERO);
        if round % 6 != 0 {
            continue;
        }
        if name != "HideWeapon" {
            hud.hidden = 0;
        }
        let names: BTreeMap<u8, String> = (0..34)
            .map(|n| (n, WORDS[usize::from(n) % WORDS.len()].to_string()))
            .collect();
        let feed: Vec<_> = hud.deaths.iter().cloned().collect();
        let chat: Vec<_> = hud.chat.iter().map(|line| format!("{line:?}")).collect();
        let sides = [Vec2::new(1280.0, 800.0), Vec2::new(320.0, 200.0), Vec2::ONE];
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                sides[random(seed) as usize % 3],
            )),
            ..Default::default()
        });
        let extras = HudExtrasContext {
            local_team: Some(["CT", "TERRORIST", "\u{e9}"][random(seed) as usize % 3]),
            local_number: random(seed) as u8 % 34,
            anim: Some(&anim),
            ..HudExtrasContext::default()
        };
        let view = HudView {
            hud: &hud,
            now,
            time_sec: now as f32,
            names: &names,
            owned: &owned,
            feed: &feed,
            chat: &chat,
            center: hud.center_print.as_deref(),
            weapon_switch_timer: 1.0,
            alive: !random(seed).is_multiple_of(4),
            suit: true,
            scoped: random(seed).is_multiple_of(4),
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
        };
        draw_cs16_hud_with_extras(&ctx, Some(&sprites), &view, &extras);
        ctx.end_pass().textures_delta.clear();
    }
    let never: Vec<_> = NAMES.iter().filter(|name| !read.contains(*name)).collect();
    assert!(never.is_empty(), "{never:?}");
}
