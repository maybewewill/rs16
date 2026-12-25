//! Which window of the game menu is in front. Escape closes that one alone; over a game the others
//! are hidden with the menu and are back with it (GameUI.dll `0x10054930`, `0x1002abd0`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuWindow {
    Console,
    Options,
    PlayerList,
    DemoPlayer,
    Password,
    DisconnectError,
    QuitPrompt,
    NewGame,
    FindServers,
}

impl MenuWindow {
    /// The console, whose key works over all the others, is the newest of those that opened at once.
    pub const ALL: [Self; 9] = [
        Self::Options,
        Self::PlayerList,
        Self::DemoPlayer,
        Self::Password,
        Self::DisconnectError,
        Self::QuitPrompt,
        Self::NewGame,
        Self::FindServers,
        Self::Console,
    ];

    /// The names of its areas in egui.
    fn areas(self) -> &'static [&'static str] {
        match self {
            Self::Console => &["cs16_vgui_console"],
            Self::Options => &[
                "cs16_vgui_options",
                "cs16_vgui_options_advanced",
                "cs16_vgui_content_control",
            ],
            Self::PlayerList => &["cs16_vgui_playerlist"],
            Self::DemoPlayer => &["cs16_vgui_demoplayer", "cs16_vgui_demo_file_dialog"],
            Self::Password => &["cs16_vgui_server_password"],
            Self::DisconnectError => &["cs16_vgui_disconnect_err"],
            // Nothing else takes a click while it is open.
            Self::QuitPrompt => &[],
            Self::NewGame => &["cs16_vgui_new_game"],
            Self::FindServers => &[
                "cs16_vgui_server_browser",
                "cs16_vgui_add_server",
                "cs16_vgui_game_info",
            ],
        }
    }
}

/// Where the picture keeps the window in front.
const FRONT: &str = "cs16_vgui_front";

/// Whether the keys are for this window: no other one is in front of it.
pub fn has_keys(ctx: &egui::Context, window: MenuWindow) -> bool {
    let front = ctx.data(|data| data.get_temp::<Option<MenuWindow>>(egui::Id::unique(FRONT)));
    front.flatten().is_none_or(|front| front == window)
}

/// The open windows, the one in front last.
#[derive(Debug, Default)]
pub struct MenuWindows {
    order: Vec<MenuWindow>,
}

impl MenuWindows {
    /// Every frame: a window comes to the front when it opens and when it is clicked. The next
    /// picture knows it from [`has_keys`].
    pub fn follow(&mut self, ctx: &egui::Context, open: impl Fn(MenuWindow) -> bool) {
        self.order.retain(|&window| open(window));
        for window in MenuWindow::ALL {
            if open(window) && !self.order.contains(&window) {
                self.order.push(window);
            }
        }
        let pressed = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(clicked) = pressed.and_then(|at| ctx.layer_id_at(at))
            && let Some(at) = self.order.iter().position(|window| {
                let mut areas = window.areas().iter();
                areas.any(|area| egui::Id::unique(area) == clicked.id)
            })
        {
            let window = self.order.remove(at);
            self.order.push(window);
        }
        let front = self.order.last().copied();
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique(FRONT), front));
    }

    /// The window in front. One that has just opened is.
    pub fn front(&self, open: impl Fn(MenuWindow) -> bool) -> Option<MenuWindow> {
        let known = |window: &MenuWindow| self.order.contains(window);
        MenuWindow::ALL
            .into_iter()
            .rfind(|window| open(*window) && !known(window))
            .or_else(|| self.order.iter().copied().rfind(|&window| open(window)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_in_front_when_it_opens_and_when_it_is_clicked() {
        let ctx = egui::Context::default();
        let mut windows = MenuWindows::default();
        let frame = |windows: &mut MenuWindows, open: &[MenuWindow], click: Option<f32>| {
            let events = click.map_or_else(Vec::new, |x| {
                let pos = egui::pos2(x, 50.0);
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            });
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                for (name, x) in [("cs16_vgui_console", 0.0), ("cs16_vgui_options", 200.0)] {
                    egui::Area::new(egui::Id::unique(name))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(x, 0.0))
                        .show(ui.ctx(), |ui| {
                            ui.allocate_exact_size(egui::Vec2::splat(100.0), egui::Sense::click())
                        });
                }
                windows.follow(ui.ctx(), |window| open.contains(&window));
            });
            out.textures_delta.clear();
            windows.front(|window| open.contains(&window))
        };
        let (console, options) = (MenuWindow::Console, MenuWindow::Options);
        assert_eq!(frame(&mut windows, &[], None), None);
        assert_eq!(frame(&mut windows, &[options], None), Some(options));
        assert!(has_keys(&ctx, options));
        let both = [console, options];
        assert_eq!(frame(&mut windows, &both, None), Some(console));
        assert!(has_keys(&ctx, console) && !has_keys(&ctx, options));
        assert_eq!(frame(&mut windows, &both, Some(250.0)), Some(options));
        assert_eq!(frame(&mut windows, &both, Some(50.0)), Some(console));
        assert_eq!(frame(&mut windows, &both, Some(500.0)), Some(console));
        // Before the next frame the newest window counts, too.
        let newest = windows.front(|w| both.contains(&w) || w == MenuWindow::PlayerList);
        assert_eq!(newest, Some(MenuWindow::PlayerList));
        assert_eq!(frame(&mut windows, &[options], None), Some(options));
    }
}
