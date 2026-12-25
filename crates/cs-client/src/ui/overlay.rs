//! The texts the engine itself puts over a game (hw.dll `SCR_UpdateScreen` `0x1024d550`).

use cs_clientcore::{NetGraphTelemetry, NotifyLine};
use cs_cvar::CVarRegistry;
use cs_vfs::Vfs;
use egui::{Color32, Vec2};

use crate::ui::hud::{
    HudExtrasContext, HudFontCtx, hud_layer, hud_measure_engine_text, hud_paint_engine_text,
    parse_con_color,
};
use crate::ui::net_graph::NetGraph;
use crate::ui::vgui2::VguiRuntime;

#[derive(Debug, Clone)]
pub struct EngineOverlay {
    /// How many prints there were and when the last one came.
    prints: u64,
    printed_at: f64,
    /// Eased from picture to picture.
    frametime: f64,
    net_graph: NetGraph,
}

impl Default for EngineOverlay {
    fn default() -> Self {
        Self {
            prints: 0,
            printed_at: f64::NEG_INFINITY,
            frametime: 0.0,
            net_graph: NetGraph::default(),
        }
    }
}

/// The game menu darkens what is under it.
fn under_menu(color: Color32, menu: bool) -> Color32 {
    if !menu {
        return color;
    }
    let half = |c: u8| ((u32::from(c) * 127 + 127) / 255) as u8;
    Color32::from_rgb(half(color.r()), half(color.g()), half(color.b()))
}

impl EngineOverlay {
    /// A map loads: what was printed does not come up over it (`Con_ClearNotify`, hw.dll
    /// `0x101bb860`).
    pub fn forget_print(&mut self, cvars: &CVarRegistry) {
        self.prints = cvars.last_print().0;
        self.printed_at = f64::NEG_INFINITY;
    }

    /// `Con_DrawNotify` (hw.dll `0x101bba50`), under every window: with `developer` the last thing
    /// printed, at the top left for `con_notifytime` seconds, and the lines of `Con_NPrintf`. Each
    /// of those ends 10 pixels from the right edge, slot `n` is `n` font heights below 20; none in
    /// the lowest 20 pixels. The shadow belongs to the font.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_notify(
        &mut self,
        ctx: &egui::Context,
        cvars: &CVarRegistry,
        now: f64,
        lines: &mut dyn Iterator<Item = (usize, &NotifyLine)>,
        menu: bool,
        runtime: &mut VguiRuntime,
        vfs: Option<&Vfs>,
    ) {
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(hud_layer());
        let mut font = Some(HudFontCtx::new(ctx, runtime, vfs));
        let (prints, text) = cvars.last_print();
        if self.prints != prints {
            self.prints = prints;
            self.printed_at = now;
        }
        if now - self.printed_at <= f64::from(cvars.get_f32("con_notifytime")) {
            let [r, g, b] = parse_con_color(cvars.get_str("con_color"))
                .unwrap_or(HudExtrasContext::default().con_color);
            let room = (screen.width() / 8.0) as usize;
            let seen = text.chars().filter(|c| (' '..='~').contains(c));
            let text: String = seen.take(room.saturating_sub(2)).collect();
            let color = under_menu(Color32::from_rgb(r, g, b), menu);
            let at = screen.min + Vec2::new(8.0, 0.0);
            hud_paint_engine_text(ctx, &painter, &mut font, at, &text, color);
        }
        for (slot, line) in lines {
            let size = hud_measure_engine_text(ctx, &mut font, &line.text);
            let y = 20.0 + slot as f32 * size.y;
            if y > screen.height() - 20.0 {
                continue;
            }
            let at = screen.min + Vec2::new((screen.width() - size.x - 10.0).trunc(), y);
            let [r, g, b] = line.color.map(|c| (c * 255.0) as u8);
            let color = under_menu(Color32::from_rgb(r, g, b), menu);
            hud_paint_engine_text(ctx, &painter, &mut font, at, &line.text, color);
        }
    }

    /// `cl_showfps` (hw.dll `0x101e0440`) and `net_graph`, over every window.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_top(
        &mut self,
        ctx: &egui::Context,
        cvars: &CVarRegistry,
        frametime: f64,
        net: Option<&NetGraphTelemetry>,
        graph_held: bool,
        runtime: &mut VguiRuntime,
        vfs: Option<&Vfs>,
    ) {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Debug,
            egui::Id::unique("cs16_engine_overlay"),
        ));
        let mut font = Some(HudFontCtx::new(ctx, runtime, vfs));
        if cvars.get_f32("cl_showfps") != 0.0 && frametime > 0.0 {
            self.frametime = frametime * 0.4 + self.frametime * 0.6;
            let text = format!("{} fps", (1.0 / self.frametime).floor());
            let at = ctx.content_rect().min + Vec2::splat(2.0);
            hud_paint_engine_text(ctx, &painter, &mut font, at, &text, Color32::WHITE);
        }
        let nothing;
        let net = match net {
            Some(net) => net,
            None => {
                nothing = NetGraphTelemetry::default();
                &nothing
            }
        };
        self.net_graph
            .draw(ctx, &painter, cvars, net, frametime, graph_held, &mut font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::vgui2::fallback_text::{PaintedText, take_painted};

    fn shown(
        overlay: &mut EngineOverlay,
        cvars: &CVarRegistry,
        mut draw: impl FnMut(&mut EngineOverlay, &egui::Context, &CVarRegistry, &mut VguiRuntime),
    ) -> Vec<PaintedText> {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0));
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let _ = take_painted();
        draw(overlay, &ctx, cvars, &mut VguiRuntime::new());
        ctx.end_pass().drop_without_applying_deltas();
        let mut texts = take_painted();
        // The font drawn without the files of the game has a shadow of its own.
        texts.retain(|text| text.color.is_opaque());
        texts
    }

    fn notify(
        overlay: &mut EngineOverlay,
        cvars: &CVarRegistry,
        now: f64,
        menu: bool,
    ) -> Vec<(String, Color32)> {
        let texts = shown(overlay, cvars, |overlay, ctx, cvars, runtime| {
            let mut none = std::iter::empty();
            overlay.draw_notify(ctx, cvars, now, &mut none, menu, runtime, None);
        });
        texts.into_iter().map(|t| (t.text, t.color)).collect()
    }

    #[test]
    fn the_last_print_stands_over_the_game_with_developer() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut overlay = EngineOverlay::default();
        cvars.info("before");
        assert!(notify(&mut overlay, &cvars, 1.0, false).is_empty());
        cvars.set("developer", "1");
        cvars.info("one");
        cvars.print("two\tis\nlonger\n");
        cvars.developer("execing a.cfg");
        let amber = Color32::from_rgb(255, 180, 30);
        let text = |text: &str, color| vec![(text.to_string(), color)];
        assert_eq!(
            notify(&mut overlay, &cvars, 2.0, false),
            text("twoislonger", amber)
        );
        // Under the game menu.
        let dark = Color32::from_rgb(127, 90, 15);
        assert_eq!(
            notify(&mut overlay, &cvars, 6.0, true),
            text("twoislonger", dark)
        );
        assert!(notify(&mut overlay, &cvars, 6.1, false).is_empty());
        cvars.set("con_color", "10 200 90");
        cvars.print(&"x".repeat(200));
        let green = Color32::from_rgb(10, 200, 90);
        assert_eq!(notify(&mut overlay, &cvars, 7.0, false)[0].1, green);
        // No colour: the default one.
        cvars.set("con_color", "red");
        assert_eq!(notify(&mut overlay, &cvars, 7.0, false)[0].1, amber);
        let long = &notify(&mut overlay, &cvars, 7.0, false)[0].0;
        assert_eq!(long.len(), 98, "800 / 8 - 2");
        // The line end of `echo` is the last print.
        cvars.execute_script("echo hello");
        assert!(notify(&mut overlay, &cvars, 7.1, false).is_empty());
        cvars.info("map");
        overlay.forget_print(&cvars);
        assert!(notify(&mut overlay, &cvars, 7.2, false).is_empty());
    }

    #[test]
    fn the_frame_rate_is_white_and_eased() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut overlay = EngineOverlay::default();
        let mut fps = |cvars: &CVarRegistry, frametime: f64| {
            shown(&mut overlay, cvars, |overlay, ctx, cvars, runtime| {
                overlay.draw_top(ctx, cvars, frametime, None, false, runtime, None);
            })
        };
        assert!(fps(&cvars, 0.01).is_empty());
        cvars.set("cl_showfps", "1");
        for _ in 0..40 {
            fps(&cvars, 0.01);
        }
        let eased = &fps(&cvars, 0.02)[0];
        // 0.4 * 0.02 + 0.6 * 0.01.
        assert_eq!(
            (eased.text.as_str(), eased.color),
            ("71 fps", Color32::WHITE)
        );
        assert_eq!(eased.rect.min, egui::Pos2::new(2.0, 2.0));
        assert!(fps(&cvars, 0.0).is_empty());
    }
}
