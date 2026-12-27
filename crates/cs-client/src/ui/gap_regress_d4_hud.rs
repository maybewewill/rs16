use super::*;
use crate::ui::vgui2::VguiRuntime;
use cs_assets::vgui_font::SchemeFontVariant;
use cs_clientcore::hud::{DeathNotice, HudState, PlayerScore};
use cs_vfs::{Vfs, VfsConfig};
use egui::{Color32, Pos2, Rect, Shape, Vec2};
use std::collections::{BTreeMap, HashSet};

fn open_retail_vfs() -> Option<Vfs> {
    if let Ok(vfs) = Vfs::discover(None, VfsConfig::default()) {
        return Some(vfs);
    }
    if std::env::var("CS16_REQUIRE_RETAIL").as_deref() == Ok("1") {
        panic!(
            "CS16_REQUIRE_RETAIL=1 set but Half-Life/cstrike retail assets could not be discovered"
        );
    }
    eprintln!("skipping retail check: Half-Life/cstrike retail assets not discovered");
    None
}

fn collect_shape_rects_and_colors(
    shapes: &[egui::epaint::ClippedShape],
) -> Vec<(Rect, Option<Color32>, Option<String>)> {
    let mut out = Vec::new();
    // HUD text is hinted atlas glyph meshes (not egui text shapes); the painter records each run.
    for run in crate::ui::vgui2::fallback_text::take_painted() {
        out.push((run.rect, Some(run.color), Some(run.text)));
    }
    for clipped in shapes {
        match &clipped.shape {
            Shape::Text(t) => {
                let text = t.galley.text().to_string();
                let col = t
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|s| s.format.color)
                    .or(Some(t.fallback_color));
                out.push((t.visual_bounding_rect(), col, Some(text)));
            }
            Shape::Mesh(m) => {
                let col = m.vertices.first().map(|v| v.color);
                out.push((m.calc_bounds(), col, None));
            }
            Shape::Vec(v) => {
                for sub in v {
                    match sub {
                        Shape::Text(t) => {
                            let text = t.galley.text().to_string();
                            let col = t
                                .galley
                                .job
                                .sections
                                .first()
                                .map(|s| s.format.color)
                                .or(Some(t.fallback_color));
                            out.push((t.visual_bounding_rect(), col, Some(text)));
                        }
                        Shape::Mesh(m) => {
                            let col = m.vertices.first().map(|v| v.color);
                            out.push((m.calc_bounds(), col, None));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// client.dll 0x10065a30 / 0x10065c00: one line, in the colour of the team of the player it names.
#[test]
fn gap_180_the_name_in_the_crosshair_is_one_line_in_the_colour_of_the_team() {
    let names = BTreeMap::from([(0u8, "AlphaT".to_string()), (1, "BravoCT".to_string())]);
    let mut state = HudState::default();
    for (number, team) in [(1, "TERRORIST"), (2, "CT")] {
        let row = PlayerScore {
            team: team.to_string(),
            attrib: 4, // the VIP has no colour of its own
            ..Default::default()
        };
        state.players.insert(number, row);
    }
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
    let painted = |state: &HudState, hud_centerid: f32, observer_mode: i32| {
        let ctx = egui::Context::default();
        let _ = crate::ui::vgui2::fallback_text::take_painted();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let owned = HashSet::new();
        let view = HudView {
            hud: state,
            now: 10.0,
            time_sec: 10.0,
            names: &names,
            owned: &owned,
            feed: &[],
            chat: &[],
            center: None,
            weapon_switch_timer: 0.0,
            alive: observer_mode == 0,
            suit: true,
            scoped: false,
            origin: glam::Vec3::ZERO,
            yaw_deg: 0.0,
        };
        let extras = HudExtrasContext {
            hud_centerid,
            observer_mode,
            ..HudExtrasContext::default()
        };
        draw_cs16_hud_with_extras(&ctx, None, &view, &extras);
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        collect_shape_rects_and_colors(&out.shapes)
            .into_iter()
            .rev() // the shadow comes first
            .find_map(|(rect, color, text)| {
                text.filter(|t| t.contains("Friend") || t.contains("Enemy") || t.contains("Host"))
                    .map(|t| (rect, color, t))
            })
    };
    let mut aim = |format: &str, values: [i16; 3], centered: f32, observer_mode: i32| {
        state.status_bar.set_text(0, format);
        for (index, value) in (1..).zip(values) {
            state.status_bar.set_value(index, value);
        }
        painted(&state, centered, observer_mode)
    };
    const MATE: &str = "1 %c1: %p2\n2  %h: %i3%%";
    let (rect, color, text) = aim(MATE, [1, 1, 87], 0.0, 0).expect("a mate");
    assert_eq!(text, " Friend: AlphaT  Health: 87%");
    assert_eq!(color, Some(TEAM_T_COLOR));
    // 25 is the height of the digits.
    assert_eq!((rect.min.x, rect.min.y), (10.0, 800.0 - 68.0));

    let (_, color, text) = aim("1 %c1: %p2", [2, 2, 0], 0.0, 0).expect("an enemy");
    assert_eq!(text, " Enemy: BravoCT");
    assert_eq!(color, Some(TEAM_CT_COLOR));

    const HOSTAGE: &str = "1 %c1  %h: %i3%%";
    let (_, color, text) = aim(HOSTAGE, [3, 0, 100], 0.0, 0).expect("a hostage");
    assert_eq!(text, " Hostage  Health: 100%");
    assert_eq!(color, Some(Color32::from_rgb(255, 178, 0)));

    let (rect, ..) = aim(HOSTAGE, [3, 0, 100], 1.0, 0).expect("in the middle");
    assert!((rect.center().x - 640.0).abs() < 2.0, "{rect:?}");
    assert!(rect.min.y > 405.0 && rect.min.y < 440.0, "{rect:?}");

    assert!(aim(HOSTAGE, [3, 0, 100], 0.0, 4).is_none(), "a spectator");
    assert!(aim(MATE, [0, 0, 0], 0.0, 0).is_none(), "nobody there");
}

/// client.dll 0x10063640: after a leading `\x02` only the name has a colour of its own.
#[test]
fn gap_183_saytext_leading_x02_colours_the_name_only() {
    let normal = Color32::from_rgb(255, 180, 30);
    let entry = HudChatEntry {
        text: "\x02Alice @ \x04Bombsite A\x01 (RADIO): Fire in the hole!".to_string(),
        team: Some("CT".to_string()),
        sender: Some("Alice".to_string()),
    };
    let spans = say_text_spans(&entry, normal, TEAM_CT_COLOR, CHAT_GREEN_COLOR);
    let got: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.color)).collect();
    assert_eq!(
        got,
        [
            ("Alice", TEAM_CT_COLOR),
            (" @ Bombsite A (RADIO): Fire in the hole!", normal)
        ]
    );
}

#[test]
fn gap_184_hud_chat_killfeed_stride_no_overlap_at_1080p_1440p() {
    let vfs = open_retail_vfs();
    let mut runtime = VguiRuntime::new();
    if let Some(ref v) = vfs {
        runtime.load_scheme_fonts(v);
    } else {
        // Synthetic 24px EngineFont at >=1024p to exercise the EngineFont stride path even without retail.
        runtime.tracker_scheme.fonts.fonts_mut().insert(
            "enginefont".to_string(),
            vec![SchemeFontVariant {
                name: "Tahoma".to_string(),
                tall: 24.0,
                weight: 600,
                ..Default::default()
            }],
        );
    }

    let mut names = BTreeMap::new();
    names.insert(0u8, "KillerA".to_string());
    names.insert(1u8, "VictimB".to_string());

    let mut state = HudState::default();
    state.players.insert(
        1,
        PlayerScore {
            team: "CT".to_string(),
            ..Default::default()
        },
    );
    state.players.insert(
        2,
        PlayerScore {
            team: "TERRORIST".to_string(),
            ..Default::default()
        },
    );

    let feed = vec![
        DeathNotice {
            killer: 1,
            victim: 2,
            headshot: false,
            weapon: "ak47".to_string(),
            ..Default::default()
        },
        DeathNotice {
            killer: 1,
            victim: 2,
            headshot: true,
            weapon: "m4a1".to_string(),
            ..Default::default()
        },
        DeathNotice {
            killer: 1,
            victim: 2,
            headshot: false,
            weapon: "awp".to_string(),
            ..Default::default()
        },
    ];
    let chat_entries = vec![
        HudChatEntry {
            text: "ChatLineOne".to_string(),
            team: Some("CT".to_string()),
            sender: None,
        },
        HudChatEntry {
            text: "ChatLineTwo".to_string(),
            team: Some("TERRORIST".to_string()),
            sender: None,
        },
        HudChatEntry {
            text: "ChatLineThree".to_string(),
            team: Some("CT".to_string()),
            sender: None,
        },
    ];
    let death_times = [9.5, 9.6, 9.7];
    let owned = HashSet::new();

    for (w, h) in [(1920.0f32, 1080.0f32), (2560.0f32, 1440.0f32)] {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        let ctx = egui::Context::default();
        let _ = crate::ui::vgui2::fallback_text::take_painted();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let hud_view = HudView {
            hud: &state,
            now: 10.0,
            time_sec: 10.0,
            names: &names,
            owned: &owned,
            feed: &feed,
            chat: &[],
            center: None,
            weapon_switch_timer: 0.0,
            alive: true,
            suit: true,
            scoped: false,
            origin: glam::Vec3::ZERO,
            yaw_deg: 0.0,
        };
        let extras = HudExtrasContext {
            hud_draw: true,
            hud_saytext_internal: true,
            chat_entries: Some(&chat_entries),
            death_times: Some(&death_times),
            ..HudExtrasContext::default()
        };
        draw_cs16_hud_with_runtime(&ctx, None, &hud_view, &extras, &mut runtime, vfs.as_ref());
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let shapes = collect_shape_rects_and_colors(&out.shapes);

        // Group text/mesh rects by vertical bands for:
        // - Killfeed (top-right: x > w * 0.5, y < h * 0.35)
        // - Chat (bottom-left: x < w * 0.4, y > h * 0.55)
        let cluster_rows = |rects: Vec<Rect>| -> Vec<(f32, f32)> {
            let mut sorted = rects;
            sorted.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
            let mut rows: Vec<(f32, f32)> = Vec::new();
            for r in sorted {
                if r.height() < 4.0 || r.width() < 4.0 {
                    continue;
                }
                if let Some(last) = rows.last_mut()
                    && (r.min.y - last.0).abs() < 6.0
                {
                    last.0 = last.0.min(r.min.y);
                    last.1 = last.1.max(r.max.y);
                    continue;
                }
                rows.push((r.min.y, r.max.y));
            }
            rows
        };

        let kf_rows = cluster_rows(
            shapes
                .iter()
                .filter(|(r, _, _)| r.min.x > w * 0.5 && r.min.y < h * 0.35)
                .map(|(r, _, _)| *r)
                .collect(),
        );
        assert!(
            kf_rows.len() >= 3,
            "GAP-184 ({w}x{h}): expected 3 killfeed rows, got {kf_rows:?}"
        );
        for pair in kf_rows.windows(2) {
            assert!(
                pair[1].0 >= pair[0].1 - 0.5,
                "GAP-184 ({w}x{h}): killfeed rows overlap: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }

        let chat_rows = cluster_rows(
            shapes
                .iter()
                .filter(|(r, _, _)| r.min.x < w * 0.4 && r.min.y > h * 0.55 && r.max.y < h - 40.0)
                .map(|(r, _, _)| *r)
                .collect(),
        );
        assert!(
            chat_rows.len() >= 3,
            "GAP-184 ({w}x{h}): expected 3 chat rows, got {chat_rows:?}"
        );
        for pair in chat_rows.windows(2) {
            // The picture of a letter may reach one pixel into the next line, as with fonts of Linux.
            assert!(
                pair[1].0 >= pair[0].1 - 1.5,
                "GAP-184 ({w}x{h}): chat rows overlap: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }
}
