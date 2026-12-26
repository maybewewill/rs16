//! The launcher's one window, drawn like a dialog of the original.

use std::sync::Arc;

use cs_assets::scheme::VguiColors;
use cs_assets::vgui_font::MarlettGlyph;
use cs_assets::vgui_res::TextAlignment;
use cs_client::launcher::{Display, GameFolder, MAX_BOTS, Options};
use cs_client::ui::vgui_assets::load_brand_logo_texture;
use cs_client::ui::vgui_theme::{VguiPalette, apply_vgui2_theme};
use cs_client::ui::vgui2::controls::{
    FrameTitleButtonKind, draw_tracker_frame_button, paint_tracker_label_rect,
    paint_tracker_marlett_glyph,
};
use cs_client::ui::vgui2::{
    TrackerCtx, VguiRuntime, draw_tracker_button_rect, draw_tracker_check_button_rect,
    draw_tracker_combo_box_rect, draw_tracker_text_entry_rect, fallback_text,
    install_scheme_fonts_into_egui, paint_tracker_bevel_rect, paint_tracker_title,
};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Sense, TextureHandle, Vec2};

/// The size of the window at 100 %.
pub const SIZE: [f32; 2] = [640.0, 420.0];
pub const TITLE: &str = "ReStrike";
const ERROR_TEXT: Color32 = Color32::from_rgb(255, 160, 0);

/// What the player asked for in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    CheckFolder,
    Browse,
    Play,
    Minimize,
    MoveWindow,
    Close,
}

pub enum Folder {
    Searching,
    Checking,
    Good(Box<GameFolder>),
    Bad(String),
}

/// A message box over the window.
pub struct Problem {
    pub title: &'static str,
    pub text: String,
}

pub struct LauncherUi {
    pub options: Options,
    pub folder: Folder,
    /// Folders of the original found on this computer.
    pub found: Vec<String>,
    pub display: Display,
    pub problem: Option<Problem>,
    pub game_runs: bool,
    rt: VguiRuntime,
    palette: VguiPalette,
    /// The files of the last good folder: its scheme and fonts dress the window.
    theme: Option<Arc<Vfs>>,
    logo: Option<TextureHandle>,
}

impl LauncherUi {
    pub fn new(ctx: &egui::Context, options: Options, display: Display) -> Self {
        let palette = VguiPalette::from(VguiColors::default());
        dress(ctx, palette);
        Self {
            options,
            folder: Folder::Searching,
            found: Vec::new(),
            display,
            problem: None,
            game_runs: false,
            rt: VguiRuntime::new(),
            palette,
            theme: None,
            logo: load_brand_logo_texture(ctx, "launcher_logo"),
        }
    }

    pub fn set_folder(&mut self, ctx: &egui::Context, checked: Result<GameFolder, String>) {
        match checked {
            Ok(game) => {
                if self
                    .options
                    .map
                    .as_ref()
                    .is_some_and(|m| !game.maps.contains(m))
                {
                    self.options.map = None;
                }
                let new_theme = self.theme.as_ref().map(|vfs| vfs.root()) != Some(&game.root);
                if new_theme {
                    self.palette = VguiPalette::from(VguiColors::load(&game.vfs));
                    dress(ctx, self.palette);
                    self.rt.invalidate_cache();
                    self.rt.load_scheme_fonts(&game.vfs);
                    install_scheme_fonts_into_egui(ctx, &game.vfs, &self.rt.scheme_fonts);
                    self.theme = Some(Arc::clone(&game.vfs));
                }
                self.folder = Folder::Good(Box::new(game));
            }
            Err(why) => self.folder = Folder::Bad(why),
        }
    }

    pub fn can_play(&self) -> bool {
        matches!(self.folder, Folder::Good(_)) && self.problem.is_none() && !self.game_runs
    }

    /// Draws a frame into the whole window. `scale` is 1.0 at 100 %.
    pub fn draw(&mut self, ctx: &egui::Context, scale: f32) -> Option<Action> {
        let window = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new((SIZE[0] * scale).round(), (SIZE[1] * scale).round()),
        );
        let mut ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("launcher"),
            egui::UiBuilder::new()
                .layer_id(egui::LayerId::background())
                .max_rect(window),
        );
        let theme = self.theme.clone();
        let tc = TrackerCtx {
            ctx,
            vfs: theme.as_deref(),
            palette: self.palette,
            screen_h: 768,
            scale,
            focus: None,
        };
        ui.painter()
            .rect_filled(window, 0.0, self.palette.control_bg);
        paint_tracker_bevel_rect(ui.painter(), window, true, self.palette);

        let enabled = self.problem.is_none();
        // Asked before the fields are drawn: Enter in one of them only ends the typing.
        let enter =
            ctx.memory(|m| m.focused().is_none()) && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut action = self.draw_header(&mut ui, &tc, window);
        action = self.draw_folder(&mut ui, &tc, enabled).or(action);
        self.draw_options(&mut ui, &tc, enabled);
        // A changed folder has to be checked before anything can start.
        action = action.or(self.draw_buttons(&mut ui, &tc, enabled, enter));
        self.draw_problem(&mut ui, &tc);
        action
    }

    fn label(
        &mut self,
        ui: &egui::Ui,
        tc: &TrackerCtx<'_>,
        at: [f32; 4],
        text: &str,
        color: Color32,
    ) {
        let place = rect(tc.scale, at);
        let painter = ui.painter().with_clip_rect(place);
        paint_tracker_label_rect(
            &painter,
            &mut self.rt,
            tc,
            place,
            text,
            "Default",
            TextAlignment::West,
            color,
            false,
            true,
        );
    }

    fn draw_header(
        &mut self,
        ui: &mut egui::Ui,
        tc: &TrackerCtx<'_>,
        window: Rect,
    ) -> Option<Action> {
        let s = tc.scale;
        let mut action = None;
        let bar = ui.interact(
            rect(s, [0.0, 0.0, SIZE[0], 30.0]),
            ui.make_persistent_id("title"),
            Sense::drag(),
        );
        if bar.drag_started_by(egui::PointerButton::Primary) {
            action = Some(Action::MoveWindow);
        }
        paint_tracker_title(
            ui.painter(),
            &mut self.rt,
            tc,
            window,
            TITLE,
            self.logo.as_ref(),
        );
        for (id, x, kind, wanted) in [
            (
                "minimize",
                594.0,
                FrameTitleButtonKind::Minimize,
                Action::Minimize,
            ),
            ("close", 615.0, FrameTitleButtonKind::Close, Action::Close),
        ] {
            if draw_tracker_frame_button(
                ui,
                &mut self.rt,
                tc,
                id,
                rect(s, [x, 8.0, 18.0, 18.0]),
                kind,
            ) {
                action = Some(wanted);
            }
        }

        if let Some(logo) = &self.logo {
            ui.painter().image(
                logo.id(),
                rect(s, [20.0, 36.0, 48.0, 48.0]),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        fallback_text::paint(
            ui.painter(),
            tc.ctx,
            egui::Align2::LEFT_CENTER,
            rect(s, [80.0, 38.0, 0.0, 26.0]).left_center(),
            "ReStrike",
            (21.0 * s).round(),
            self.palette.bright_text,
        );
        let line = concat!(
            env!("CARGO_PKG_VERSION"),
            ": Counter-Strike 1.6 on a new engine in Rust"
        );
        self.label(
            ui,
            tc,
            [80.0, 64.0, 540.0, 18.0],
            line,
            self.palette.dim_text,
        );
        action
    }

    fn draw_folder(
        &mut self,
        ui: &mut egui::Ui,
        tc: &TrackerCtx<'_>,
        enabled: bool,
    ) -> Option<Action> {
        let s = tc.scale;
        let mut action = None;
        self.label(
            ui,
            tc,
            [20.0, 94.0, 480.0, 18.0],
            "Counter-Strike 1.6 folder",
            self.palette.base_text,
        );

        // A list to choose from with a field to type in on top of it.
        let mut width = 486.0;
        if !self.found.is_empty() {
            let mut chosen = self
                .found
                .iter()
                .position(|f| *f == self.options.folder)
                .unwrap_or(usize::MAX);
            let place = rect(s, [20.0, 114.0, width, 24.0]);
            if draw_tracker_combo_box_rect(
                ui,
                &mut self.rt,
                tc,
                "found",
                place,
                &self.found,
                &mut chosen,
                enabled,
            ) && let Some(folder) = self.found.get(chosen)
            {
                self.options.folder.clone_from(folder);
                action = Some(Action::CheckFolder);
            }
            width -= 19.0;
        }
        let place = rect(s, [20.0, 114.0, width, 24.0]);
        if draw_tracker_text_entry_rect(
            ui,
            &mut self.rt,
            tc,
            "folder",
            place,
            &mut self.options.folder,
            false,
            false,
            enabled,
        ) {
            action = Some(Action::CheckFolder);
        }
        let typing = ui.memory(|m| m.focused().is_some());
        if let Folder::Good(game) = &self.folder
            && !typing
            && action.is_none()
        {
            self.options.folder = game.root.display().to_string();
        }
        if draw_tracker_button_rect(
            ui,
            &mut self.rt,
            tc,
            "browse",
            rect(s, [516.0, 114.0, 104.0, 24.0]),
            "Browse...",
            TextAlignment::Center,
            false,
            enabled,
        )
        .clicked()
        {
            action = Some(Action::Browse);
        }

        let (text, color) = match &self.folder {
            Folder::Searching => ("Looking for the game...".to_string(), self.palette.dim_text),
            Folder::Checking => ("Checking the folder...".to_string(), self.palette.dim_text),
            Folder::Good(game) => {
                let maps = game.maps.len();
                let word = if maps == 1 { "map" } else { "maps" };
                (
                    format!("Counter-Strike 1.6 found, {maps} {word}."),
                    self.palette.bright_control_text,
                )
            }
            Folder::Bad(why) => (why.clone(), ERROR_TEXT),
        };
        let mut x = 20.0;
        if matches!(self.folder, Folder::Good(_))
            && paint_tracker_marlett_glyph(
                ui.painter(),
                &mut self.rt,
                tc,
                rect(s, [x, 142.0, 14.0, 18.0]),
                MarlettGlyph::CHECK,
                color,
            )
        {
            x += 18.0;
        }
        self.label(ui, tc, [x, 142.0, 620.0 - x, 18.0], &text, color);
        action
    }

    fn section(&mut self, ui: &egui::Ui, tc: &TrackerCtx<'_>, x: f32, width: f32, title: &str) {
        let s = tc.scale;
        self.label(
            ui,
            tc,
            [x, 170.0, width, 18.0],
            title,
            self.palette.bright_text,
        );
        let line = rect(s, [x, 189.0, width, 0.0]);
        for (y, color) in [
            (line.top(), self.palette.border_dark),
            (line.top() + 1.0, self.palette.border_bright),
        ] {
            ui.painter().rect_filled(
                Rect::from_min_size(Pos2::new(line.left(), y), Vec2::new(line.width(), 1.0)),
                0.0,
                color,
            );
        }
    }

    fn draw_options(&mut self, ui: &mut egui::Ui, tc: &TrackerCtx<'_>, enabled: bool) {
        let s = tc.scale;
        let text = self.palette.base_text;
        self.section(ui, tc, 20.0, 290.0, "Video");
        self.section(ui, tc, 330.0, 290.0, "Game");

        self.label(ui, tc, [20.0, 200.0, 90.0, 24.0], "Display mode", text);
        let modes = ["In a window".to_string(), "Full screen".to_string()];
        let mut mode = usize::from(self.options.fullscreen);
        let place = rect(s, [116.0, 200.0, 194.0, 24.0]);
        if draw_tracker_combo_box_rect(
            ui,
            &mut self.rt,
            tc,
            "mode",
            place,
            &modes,
            &mut mode,
            enabled,
        ) {
            self.options.fullscreen = mode == 1;
        }

        self.label(ui, tc, [20.0, 232.0, 90.0, 24.0], "Resolution", text);
        let sizes = self.display.sizes(self.options.fullscreen);
        let mut names = vec![match self.display.desktop {
            Some((w, h)) => format!("Desktop ({w} x {h})"),
            None => "Desktop".into(),
        }];
        names.extend(sizes.iter().map(|(w, h)| format!("{w} x {h}")));
        // A size this screen cannot show counts as the desktop's, as in the arguments.
        let mut size = self
            .options
            .resolution
            .and_then(|r| sizes.iter().position(|&s| s == r))
            .map_or(0, |at| at + 1);
        let place = rect(s, [116.0, 232.0, 194.0, 24.0]);
        if draw_tracker_combo_box_rect(
            ui,
            &mut self.rt,
            tc,
            "size",
            place,
            &names,
            &mut size,
            enabled,
        ) {
            self.options.resolution = size.checked_sub(1).map(|at| sizes[at]);
        }

        let mut maps = vec!["Main menu".to_string()];
        if let Folder::Good(game) = &self.folder {
            maps.extend(game.maps.iter().cloned());
        }
        self.label(ui, tc, [330.0, 200.0, 90.0, 24.0], "Start with", text);
        let mut map = self
            .options
            .map
            .as_ref()
            .and_then(|m| maps.iter().skip(1).position(|name| name == m))
            .map_or(0, |at| at + 1);
        let place = rect(s, [426.0, 200.0, 194.0, 24.0]);
        let has_maps = enabled && maps.len() > 1;
        if draw_tracker_combo_box_rect(
            ui,
            &mut self.rt,
            tc,
            "map",
            place,
            &maps,
            &mut map,
            has_maps,
        ) {
            self.options.map = (map > 0).then(|| maps[map].clone());
        }

        self.label(ui, tc, [330.0, 232.0, 90.0, 24.0], "Bots", text);
        let counts: Vec<String> = (0..=MAX_BOTS)
            .map(|n| if n == 0 { "None".into() } else { n.to_string() })
            .collect();
        let mut bots = usize::from(self.options.bots);
        let place = rect(s, [426.0, 232.0, 194.0, 24.0]);
        let has_bots = has_maps && self.options.map.is_some();
        if draw_tracker_combo_box_rect(
            ui,
            &mut self.rt,
            tc,
            "bots",
            place,
            &counts,
            &mut bots,
            has_bots,
        ) {
            self.options.bots = bots as u8;
        }

        draw_tracker_check_button_rect(
            ui,
            &mut self.rt,
            tc,
            "console",
            rect(s, [327.0, 264.0, 293.0, 20.0]),
            &mut self.options.console,
            "Open the console at the start",
            enabled,
        );

        self.label(
            ui,
            tc,
            [20.0, 294.0, 600.0, 18.0],
            "Extra start arguments",
            text,
        );
        draw_tracker_text_entry_rect(
            ui,
            &mut self.rt,
            tc,
            "extra",
            rect(s, [20.0, 314.0, 600.0, 24.0]),
            &mut self.options.extra,
            false,
            false,
            enabled,
        );
    }

    fn draw_buttons(
        &mut self,
        ui: &mut egui::Ui,
        tc: &TrackerCtx<'_>,
        enabled: bool,
        enter: bool,
    ) -> Option<Action> {
        let s = tc.scale;
        let mut action = None;
        if self.game_runs {
            self.label(
                ui,
                tc,
                [20.0, 346.0, 600.0, 18.0],
                "The game is running.",
                self.palette.bright_control_text,
            );
        }
        draw_tracker_check_button_rect(
            ui,
            &mut self.rt,
            tc,
            "keep_open",
            rect(s, [17.0, 380.0, 300.0, 20.0]),
            &mut self.options.keep_open,
            "Keep the launcher open",
            enabled,
        );
        let can_play = self.can_play();
        let play = draw_tracker_button_rect(
            ui,
            &mut self.rt,
            tc,
            "play",
            rect(s, [404.0, 378.0, 104.0, 24.0]),
            "Play",
            TextAlignment::Center,
            can_play,
            can_play,
        );
        if can_play && (play.clicked() || enter) {
            action = Some(Action::Play);
        }
        if draw_tracker_button_rect(
            ui,
            &mut self.rt,
            tc,
            "quit",
            rect(s, [516.0, 378.0, 104.0, 24.0]),
            "Close",
            TextAlignment::Center,
            false,
            enabled,
        )
        .clicked()
        {
            action = Some(Action::Close);
        }
        action
    }

    fn draw_problem(&mut self, ui: &mut egui::Ui, tc: &TrackerCtx<'_>) {
        let Some(problem) = self.problem.take() else {
            return;
        };
        let s = tc.scale;
        let frame = rect(s, [90.0, 110.0, 460.0, 190.0]);
        ui.painter()
            .rect_filled(frame, 0.0, self.palette.control_bg);
        paint_tracker_bevel_rect(ui.painter(), frame, true, self.palette);
        paint_tracker_title(
            ui.painter(),
            &mut self.rt,
            tc,
            frame,
            problem.title,
            self.logo.as_ref(),
        );
        let place = rect(s, [110.0, 146.0, 420.0, 108.0]);
        paint_tracker_label_rect(
            &ui.painter().with_clip_rect(place),
            &mut self.rt,
            tc,
            place,
            &problem.text,
            "Default",
            TextAlignment::NorthWest,
            self.palette.base_text,
            true,
            true,
        );
        let ok = draw_tracker_button_rect(
            ui,
            &mut self.rt,
            tc,
            "problem_ok",
            rect(s, [268.0, 264.0, 104.0, 24.0]),
            "OK",
            TextAlignment::Center,
            true,
            true,
        );
        let key = ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
        if !ok.clicked() && !key {
            self.problem = Some(problem);
        }
    }
}

fn dress(ctx: &egui::Context, palette: VguiPalette) {
    apply_vgui2_theme(ctx, palette);
    // The lines of an open list touch each other.
    ctx.all_styles_mut(|style| style.spacing.item_spacing = Vec2::ZERO);
}

/// `[x, y, width, height]` at 100 % as whole pixels of the window.
fn rect(scale: f32, [x, y, w, h]: [f32; 4]) -> Rect {
    let px = |v: f32| (v * scale).round();
    Rect::from_min_max(Pos2::new(px(x), px(y)), Pos2::new(px(x + w), px(y + h)))
}

#[cfg(test)]
mod tests;
