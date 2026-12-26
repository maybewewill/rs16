//! `cl_showpos 1`.

use cs_client::ui::{FrameTelemetry, draw_showpos};
use cs_cvar::CVarRegistry;
use egui::{Pos2, Rect};

fn telemetry() -> FrameTelemetry {
    FrameTelemetry {
        pos: [128.25, -256.50, 64.00],
        yaw_deg: 135.5,
        pitch_deg: -12.25,
        speed: 250.0,
    }
}

/// The texts of one picture, a line each.
fn run_frame(mut draw: impl FnMut(&egui::Context)) -> String {
    let ctx = egui::Context::default();
    // Telemetry text is drawn as hinted VGUI2 glyph meshes; the painter records each run.
    cs_client::ui::vgui2::fallback_text::set_capture(true);
    let _ = cs_client::ui::vgui2::fallback_text::take_painted();
    ctx.begin_pass(egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
        ..Default::default()
    });
    draw(&ctx);
    ctx.end_pass().drop_without_applying_deltas();
    let texts = cs_client::ui::vgui2::fallback_text::take_painted();
    let texts: Vec<_> = texts.into_iter().map(|run| run.text).collect();
    texts.join("\n")
}

#[test]
fn cl_showpos_draws_place_view_and_speed() {
    let t = telemetry();
    let mut cvars = CVarRegistry::new_with_defaults();
    assert_eq!(run_frame(|ctx| draw_showpos(ctx, &cvars, &t)), "");
    cvars.set("cl_showpos", "1");
    let text = run_frame(|ctx| draw_showpos(ctx, &cvars, &t));
    for line in [
        "pos: 128.25 -256.50 64.00",
        "ang: -12.25 135.50 0.00",
        "vel: 250.00",
    ] {
        assert!(text.contains(line), "missing {line}: {text}");
    }
}
