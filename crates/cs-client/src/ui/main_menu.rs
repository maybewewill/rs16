//! Iconic CS 1.6 Main Menu (stitched `800_*_loading.tga` background + bottom-left menu items),
//! `New Game` VGUI2 dialog, and `Find Servers` VGUI2 dialog.

use cs_assets::scheme::{BackgroundLayout, LocalizationTable, load_menu_background};
use cs_assets::vgui_res::TextAlignment;
use cs_assets::vgui_scripts::{GameMenuEntry, SettingsScript};
use cs_cvar::{CVarRegistry, EngineAction};
use cs_vfs::Vfs;
use egui::{Color32, Pos2, Rect, Sense, TextureHandle, Vec2};

use crate::ui::SizedArea;
use crate::ui::new_game::NewGameUi;
use crate::ui::screens::{ServerBrowserRenderCtx, ServerBrowserUi};
use crate::ui::vgui_theme::VguiPalette;
use crate::ui::vgui2::{VguiRuntime, VguiTextDrawOpts, VguiUiSound};

/// The menu background: every tile is a picture of its own.
pub struct MenuBackgroundTextures {
    layout: BackgroundLayout,
    pictures: Vec<TextureHandle>,
}

impl MenuBackgroundTextures {
    /// `hd` is the `ModData` key `hd_background`.
    pub fn load(ctx: &egui::Context, vfs: &Vfs, hd: bool) -> Option<Self> {
        let background = load_menu_background(vfs, hd).ok()?;
        let pictures = background.pictures.iter().map(|picture| {
            let size = [picture.width as usize, picture.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            ctx.load_texture("cs16_menu_background", image, egui::TextureOptions::LINEAR)
        });
        Some(Self {
            pictures: pictures.collect(),
            layout: background.layout,
        })
    }

    fn paint(&self, painter: &egui::Painter, screen: Rect) {
        let window = (
            screen.width().round() as i32,
            screen.height().round() as i32,
        );
        for (tile, picture) in self.layout.tiles.iter().zip(&self.pictures) {
            let [w, h] = picture.size();
            let [x0, y0, x1, y1] = self
                .layout
                .place(tile, (w as i32, h as i32), window)
                .map(|v| v as f32);
            painter.image(
                picture.id(),
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
                    .translate(screen.min.to_vec2()),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }
}

/// Render context for [`MainMenuUi`].
pub struct MainMenuRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub available_maps: &'a [String],
    pub in_game: bool,
    pub background: Option<&'a MenuBackgroundTextures>,
    pub steam_icon: Option<&'a TextureHandle>,
    pub palette: VguiPalette,
    /// No other window has the keyboard.
    pub has_keys: bool,
    /// The loading window or its error is open: the original shows them on the picture alone,
    /// without the menu.
    pub loading: bool,
}

pub struct MainMenuUi {
    pub visible: bool,
    pub new_game_open: bool,
    pub find_servers_open: bool,
    pub server_browser: ServerBrowserUi,
    new_game: NewGameUi,
    pub game_menu: Vec<GameMenuEntry>,
    pub settings_script: Option<SettingsScript>,
    pub loc: Option<LocalizationTable>,
    /// Retail `resource/game_menu.tga` (+ `_mouseover.tga`) bottom-left logo banner from VFS.
    /// The stretched logo and its height in the file.
    game_menu_logo: Option<(egui::TextureHandle, f32)>,
    game_menu_logo_hover: Option<(egui::TextureHandle, f32)>,
    game_menu_logo_scale: Option<f32>,
    /// Clean-room fallback `rs16` brand emblem rendered only when VFS lacks `game_menu.tga`.
    logo: Option<egui::TextureHandle>,
    logo_tried: bool,
    /// The armed (highlighted) entry: the first visible one until the mouse or an arrow key arms
    /// another one.
    armed_item: Option<usize>,
    /// An arrow key armed it: the mouse arms nothing until it moves.
    armed_by_key: bool,
    roll: RowRoll,
}

/// How the entries of the game menu come up (GameUI.dll 0x10041BA0, 0x10041E40, 0x10040D50): none
/// for a quarter of a second after a game begins or ends, then from the last to the first, one
/// each 0.04 s, those that are not in the menu now included. Opening the menu starts it as well.
#[derive(Default)]
struct RowRoll {
    open: bool,
    in_game: bool,
    game_changed: Option<f64>,
    started: Option<f64>,
}

impl RowRoll {
    /// The first entry of `count` that is drawn, and whether the last picture still lacked some.
    fn step(&mut self, open: bool, in_game: bool, now: f64, count: usize) -> (usize, bool) {
        if in_game != self.in_game {
            self.game_changed = Some(now);
        }
        let changed = self.game_changed.is_some_and(|at| now - at < 0.25);
        if open && (changed || !self.open) {
            self.started = Some(now);
        }
        (self.open, self.in_game) = (open, in_game);
        // The menu has two panels an entry and its scroll bar: each shows 0.02 s after the next.
        let steps = self.started.map(|at| ((now - at) / 0.02) as usize);
        match steps {
            None => (0, false),
            Some(steps) if steps > 2 * count => {
                self.started = None;
                (0, true)
            }
            Some(steps) => (count - steps / 2, true),
        }
    }
}

impl Default for MainMenuUi {
    fn default() -> Self {
        Self {
            visible: true,
            new_game_open: false,
            find_servers_open: false,
            server_browser: ServerBrowserUi::default(),
            new_game: NewGameUi::default(),
            game_menu: Vec::new(),
            settings_script: None,
            loc: None,
            game_menu_logo: None,
            game_menu_logo_hover: None,
            game_menu_logo_scale: None,
            logo: None,
            logo_tried: false,
            armed_item: None,
            armed_by_key: false,
            roll: RowRoll::default(),
        }
    }
}

pub struct MenuCommands {
    pub actions: Vec<EngineAction>,
    pub open_options: bool,
    pub open_player_list: bool,
    pub open_demo_player: bool,
    pub resume_game: bool,
}

impl MainMenuUi {
    /// Runs one `GameMenu.res` row command (see [`run_game_menu_command`]).
    #[cfg(test)]
    fn dispatch_game_menu_command(
        &mut self,
        command: &str,
        cvars: &mut CVarRegistry,
        out: &mut MenuCommands,
    ) {
        run_game_menu_command(
            &mut self.new_game_open,
            &mut self.find_servers_open,
            &mut self.server_browser,
            command,
            cvars,
            out,
        );
    }

    pub fn open_new_game_bots_tab(&mut self) {
        self.new_game_open = true;
        self.new_game.show_bots_tab();
    }

    pub fn open_new_game_bot_skill_tab(&mut self) {
        self.new_game_open = true;
        self.new_game.show_bot_skill_tab();
    }

    pub fn load_resources(&mut self, vfs: &Vfs, lang: &str) {
        self.game_menu = GameMenuEntry::load(vfs);
        self.settings_script = SettingsScript::load(vfs, "settings.scr");
        self.loc = Some(LocalizationTable::load_language(vfs, lang));
        cs_assets::vgui_font::set_font_language(lang);
        self.clear_texture_caches();
    }

    /// Clear cached `egui::TextureHandle`s (call when VFS changes or GPU renderer backend is rebuilt).
    pub fn clear_texture_caches(&mut self) {
        self.game_menu_logo = None;
        self.game_menu_logo_hover = None;
        self.game_menu_logo_scale = None;
        self.logo = None;
        self.logo_tried = false;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        cvars: &mut CVarRegistry,
        m: &MainMenuRenderCtx<'_>,
    ) -> MenuCommands {
        let mut out = MenuCommands {
            actions: Vec::new(),
            open_options: false,
            open_player_list: false,
            open_demo_player: false,
            resume_game: false,
        };

        let source_entries = if self.game_menu.is_empty() {
            fallback_game_menu()
        } else {
            self.game_menu.clone()
        };
        let now = ctx.input(|i| i.time);
        let shown = self.visible && !m.loading;
        let (first_drawn, rolling) = self.roll.step(shown, m.in_game, now, source_entries.len());
        if !self.visible && !m.loading {
            return out;
        }

        let palette = m.palette;
        let in_game = m.in_game && !m.loading;
        let screen = ctx.content_rect();

        // 1. Background (full iconic CS 1.6 artwork when on main menu, subtle dim tint when paused over map)
        egui::Area::new(egui::Id::unique("cs16_menu_bg"))
            .fade_in(false)
            .order(egui::Order::Background)
            .fixed_pos(screen.min)
            .interactable(false)
            .show_sized(ctx, screen.size(), |ui| {
                let painter = ui.painter();
                if !in_game {
                    if let Some(background) = m.background {
                        background.paint(painter, screen);
                    } else {
                        painter.rect_filled(screen, 0.0, Color32::from_rgb(28, 32, 24));
                    }
                } else {
                    painter.rect_filled(screen, 0.0, Color32::from_black_alpha(128));
                }
            });

        if m.loading {
            return out;
        }

        // 2. The game menu column (`resource/GameMenu.res`, `TrackerScheme` `MenuLarge`).
        // GameUI.dll 0x1003E590, 0x100410B0, 0x10041BA0 and 0x1003E1D0, every length scaled by
        // `max(1, height / 720)` and cut to whole pixels: a 44 high task bar at the bottom holds
        // the logo, `MenuItemHeight` rows end where the task bar begins, the
        // text sits 4 to the right of `GameMenuInset`, centred in its row, and the inset shrinks
        // to 0.7 up to 1024 pixels of width.
        let s_menu = (screen.height() / 720.0).max(1.0);
        let inset = (110.0 * s_menu).trunc();
        let inset = if screen.width() > 1024.0 {
            inset
        } else {
            (inset * 0.7).trunc()
        };
        let menu_x = screen.min.x + inset;
        let item_pitch = (48.0 * s_menu).trunc();
        let taskbar_top = screen.max.y - (44.0 * s_menu).trunc();
        let loc_ref = m.loc.or(self.loc.as_ref());
        let visible_entries: Vec<(usize, GameMenuEntry)> = source_entries
            .into_iter()
            .enumerate()
            .filter(|(_, e)| game_menu_entry_visible(e, in_game))
            .collect();
        if rolling {
            let first = visible_entries.first().map(|&(entry, _)| entry);
            self.armed_item = first.filter(|_| first_drawn == 0 && self.roll.started.is_none());
            self.armed_by_key = false;
        }
        let rows = visible_entries.len().max(1) as f32;
        let menu_top = taskbar_top - rows * item_pitch;

        // Retail `resource/game_menu.tga` (+ `game_menu_mouseover.tga` on hover) in the task bar,
        // centred there by its unscaled height, falling back to the clean-room `RESTRIKE` emblem
        // and wordmark only when the VFS lacks Steam assets (no game folder yet). OpenGL filters
        // colour and alpha apart, which gives darker edges than egui's premultiplied textures:
        // the pictures are stretched here.
        if self.game_menu_logo_scale != Some(s_menu) {
            self.game_menu_logo_scale = Some(s_menu);
            let load = |file: &str| {
                let img = cs_assets::scheme::load_image_rgba(m.vfs?, file).ok()?;
                let from = [img.width as usize, img.height as usize];
                if from[0] == 0 || from[1] == 0 {
                    return None;
                }
                let to = from.map(|side| (side as f32 * s_menu) as usize);
                let pixels = crate::ui::vgui2::runtime::scale_bilinear(&img.rgba, from, to);
                let image = egui::ColorImage::from_rgba_unmultiplied(to, &pixels);
                let texture = ctx.load_texture(file, image, egui::TextureOptions::NEAREST);
                Some((texture, from[1] as f32))
            };
            self.game_menu_logo = load("resource/game_menu.tga");
            self.game_menu_logo_hover = load("resource/game_menu_mouseover.tga");
        }
        if let Some((retail_logo, height)) = &self.game_menu_logo {
            let draw_sz = retail_logo.size_vec2();
            let bar = screen.max.y - taskbar_top;
            let min = Pos2::new(menu_x, taskbar_top + ((bar - height) / 2.0).trunc());
            let uv_full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            egui::Area::new(egui::Id::unique("cs16_menu_logo"))
                .fade_in(false)
                .order(egui::Order::Middle)
                .fixed_pos(min)
                .show_sized(ctx, draw_sz, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(draw_sz, Sense::hover());
                    let active_tex = if resp.hovered() {
                        self.game_menu_logo_hover
                            .as_ref()
                            .map_or(retail_logo, |(texture, _)| texture)
                    } else {
                        retail_logo
                    };
                    ui.painter()
                        .image(active_tex.id(), rect, uv_full, Color32::WHITE);
                });
        } else {
            if !self.logo_tried {
                self.logo_tried = true;
                self.logo =
                    crate::ui::vgui_assets::load_brand_logo_texture(ctx, "cs16_menu_brand_logo");
            }
            if !in_game && let Some(logo) = &self.logo {
                let icon_sz = (28.0 * s_menu).round();
                let min = Pos2::new(menu_x - 5.0 * s_menu, screen.max.y - (14.0 + 28.0) * s_menu);
                let icon_rect = Rect::from_min_size(min, Vec2::splat(icon_sz));
                let uv_full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let menu_gold = Color32::from_rgb(236, 227, 20);
                let shadow_col = Color32::from_black_alpha(165);

                const MENU_LOGO_FONT_FACTOR: f32 = 0.775;
                let mut tracker_fonts = runtime.tracker_scheme.fonts.clone();
                if let Some(variants) = tracker_fonts.fonts_mut().get_mut("menularge") {
                    for v in variants.iter_mut() {
                        v.tall = (v.tall * MENU_LOGO_FONT_FACTOR * s_menu).round();
                    }
                }
                let word_pos = Pos2::new(
                    icon_rect.right() + (8.0 * s_menu).round(),
                    icon_rect.top() + (1.0 * s_menu).round(),
                );
                let word_rect =
                    Rect::from_min_size(word_pos, Vec2::new((220.0 * s_menu).round(), icon_sz));
                let shadow_off = Vec2::splat(s_menu.round().max(1.0));

                egui::Area::new(egui::Id::unique("cs16_menu_logo"))
                    .fade_in(false)
                    .order(egui::Order::Middle)
                    .fixed_pos(min)
                    .interactable(false)
                    .show_sized(ctx, screen.size(), |ui| {
                        let painter = ui.painter();
                        painter.image(
                            logo.id(),
                            icon_rect.translate(shadow_off),
                            uv_full,
                            shadow_col,
                        );
                        painter.image(logo.id(), icon_rect, uv_full, menu_gold);
                        let opts = VguiTextDrawOpts {
                            align: TextAlignment::West,
                            process_hotkey: false,
                            proportional_scale: false,
                        };
                        runtime.font_atlas.paint_text(
                            painter,
                            ctx,
                            m.vfs,
                            &tracker_fonts,
                            "tracker",
                            "MenuLarge",
                            480,
                            word_rect.translate(shadow_off),
                            "RESTRIKE",
                            shadow_col,
                            opts,
                        );
                        runtime.font_atlas.paint_text(
                            painter,
                            ctx,
                            m.vfs,
                            &tracker_fonts,
                            "tracker",
                            "MenuLarge",
                            480,
                            word_rect,
                            "RESTRIKE",
                            menu_gold,
                            opts,
                        );
                    });
            }
        }

        let mut clicked_cmd: Option<String> = None;
        if m.has_keys && !self.new_game_open && !self.find_servers_open {
            clicked_cmd = menu_keys(
                &mut self.armed_item,
                &mut self.armed_by_key,
                ctx,
                &visible_entries,
                loc_ref,
            );
        }
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
            self.armed_by_key = false;
        }
        let mouse_arms = !self.armed_by_key;
        egui::Area::new(egui::Id::unique("cs16_main_menu_items"))
            .fade_in(false)
            .order(egui::Order::Middle)
            .fixed_pos(Pos2::new(menu_x, menu_top))
            .show_sized(ctx, Vec2::new(300.0 * s_menu, rows * item_pitch), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut armed = self.armed_item;
                for (row, entry) in &visible_entries {
                    let raw_label = words(loc_ref, &entry.label);
                    let label = raw_label.trim();
                    if label.is_empty() || *row < first_drawn {
                        // A blank `GameMenu.res` entry is a spacer of one item height.
                        ui.allocate_exact_size(Vec2::new(10.0, item_pitch), Sense::hover());
                        continue;
                    }
                    let (clicked, hovered) = menu_item_vgui(
                        ui,
                        runtime,
                        m.vfs,
                        label,
                        s_menu,
                        item_pitch,
                        armed == Some(*row),
                        mouse_arms,
                    );
                    if hovered && mouse_arms {
                        armed = Some(*row);
                    }
                    if clicked {
                        clicked_cmd = Some(entry.command.clone());
                    }
                }
                self.armed_item = armed;
            });
        if let Some(cmd) = clicked_cmd {
            runtime.push_ui_sound(VguiUiSound::MenuItem);
            if matches!(
                cmd.as_str(),
                "OpenCreateMultiplayerGameDialog" | "OpenServerBrowser" | "OpenOptionsDialog"
            ) {
                runtime.push_ui_sound(VguiUiSound::DialogOpen);
            }
            run_game_menu_command(
                &mut self.new_game_open,
                &mut self.find_servers_open,
                &mut self.server_browser,
                &cmd,
                cvars,
                &mut out,
            );
        }

        // 3. `New Game`.
        let loc = m.loc.or(self.loc.as_ref());
        let script = self.settings_script.as_ref();
        let open = &mut self.new_game_open;
        let start = self
            .new_game
            .show(ctx, runtime, open, cvars, m, loc, script);
        out.actions.extend(start);

        // 4. `Find Servers` full 6-tab VGUI2 Server Browser window (`DialogServerBrowser.res`)
        if self.find_servers_open {
            self.server_browser.open = true;
            let sb_ctx = ServerBrowserRenderCtx {
                vfs: m.vfs,
                loc: m.loc.or(self.loc.as_ref()),
                palette,
                steam_icon: m.steam_icon,
            };
            if let Some(addr) = self.server_browser.show(ctx, runtime, &sb_ctx) {
                out.actions.push(EngineAction::Connect(addr));
            }
            if !self.server_browser.open {
                self.find_servers_open = false;
            }
        } else {
            // The dialog is gone: a running A2S refresh must not keep querying in the background.
            self.server_browser.stop_refresh();
        }

        out
    }
}

/// Runs one `GameMenu.res` row command. `Quit` raises the GameUI `QuitConfirmation` box
/// (`EngineAction::QuitPrompt`, answered by OK/Cancel) instead of exiting outright.
fn run_game_menu_command(
    new_game_open: &mut bool,
    find_servers_open: &mut bool,
    server_browser: &mut ServerBrowserUi,
    command: &str,
    cvars: &mut CVarRegistry,
    out: &mut MenuCommands,
) {
    match command {
        "ResumeGame" => out.resume_game = true,
        "Disconnect" => out.actions.push(EngineAction::Disconnect),
        "OpenPlayerListDialog" => out.open_player_list = true,
        "OpenCreateMultiplayerGameDialog" => *new_game_open = true,
        "OpenServerBrowser" => {
            *find_servers_open = true;
            server_browser.open = true;
        }
        "OpenOptionsDialog" => out.open_options = true,
        "Quit" => out.actions.push(EngineAction::QuitPrompt),
        cmd => {
            if let Some(rest) = cmd.strip_prefix("engine ") {
                out.actions.extend(cvars.execute_script(rest));
            }
        }
    }
}

/// Retail `CGameMenu::UpdateMenuItemState`: `OnlyInGame` rows need a running game, `notmulti`
/// rows hide in a multiplayer game and `notsingle` rows (`Disconnect`, `PlayerList`) hide
/// outside one. A running CS game is always multiplayer, so `in_game` doubles as the flag.
pub fn game_menu_entry_visible(e: &GameMenuEntry, in_game: bool) -> bool {
    !(e.only_in_game && !in_game) && !(e.not_multi && in_game) && !(e.not_single && !in_game)
}

/// `Menu::OnKeyCodeTyped` (GameUI.dll 0x10076080, 0x10075ad0): the up and down arrows arm the
/// next entry, past blank rows and round the ends, and Enter chooses the armed one. Returns the
/// chosen command.
fn menu_keys(
    armed_item: &mut Option<usize>,
    armed_by_key: &mut bool,
    ctx: &egui::Context,
    entries: &[(usize, GameMenuEntry)],
    loc: Option<&LocalizationTable>,
) -> Option<String> {
    let rows: Vec<&(usize, GameMenuEntry)> = entries
        .iter()
        .filter(|(_, e)| {
            let label = words(loc, &e.label);
            !label.trim().is_empty()
        })
        .collect();
    let pressed: Vec<egui::Key> = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    key, pressed: true, ..
                } => Some(*key),
                _ => None,
            })
            .collect()
    });
    for key in pressed {
        let armed = rows.iter().position(|(row, _)| *armed_item == Some(*row));
        let next = match key {
            egui::Key::ArrowDown => armed.map_or(0, |at| at + 1) % rows.len().max(1),
            egui::Key::ArrowUp => armed.filter(|&at| at > 0).unwrap_or(rows.len()).max(1) - 1,
            egui::Key::Enter => match armed {
                Some(at) => return Some(rows[at].1.command.clone()),
                None => continue,
            },
            _ => continue,
        };
        *armed_item = rows.get(next).map(|(row, _)| *row);
        *armed_by_key = true;
    }
    None
}

/// Text colour of a game-menu row: the pressed row uses `DepressedMenuColor`, a hovered/armed
/// row `ArmedMenuColor`, any other `MenuColor` (`Button::GetButtonFgColor`).
fn menu_item_text_color(
    pressed: bool,
    lit: bool,
    menu: Color32,
    armed: Color32,
    depressed: Color32,
) -> Color32 {
    if pressed {
        depressed
    } else if lit {
        armed
    } else {
        menu
    }
}

/// One game-menu row (`TrackerScheme`: `MenuLarge` text in `MenuColor`, the armed row in
/// `ArmedMenuColor` over an additive `MenuBlurLarge` glow in `BlurMenuColor`). The row is
/// `pitch` tall and the text baseline sits three quarters down it; fonts scale with `s`. The mouse
/// over it lights it too when `mouse_arms`. Returns `(clicked, hovered)`.
#[allow(clippy::too_many_arguments)]
fn menu_item_vgui(
    ui: &mut egui::Ui,
    runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
    label: &str,
    s: f32,
    pitch: f32,
    armed: bool,
    mouse_arms: bool,
) -> (bool, bool) {
    let ctx = ui.ctx().clone();
    let screen_h = 480;
    let scale_fonts = false;
    let mut tracker_fonts = runtime.tracker_scheme.fonts.clone();
    for name in ["menularge", "menublurlarge"] {
        if let Some(variants) = tracker_fonts.fonts_mut().get_mut(name) {
            for v in variants.iter_mut() {
                v.tall = (v.tall * s).trunc();
                v.blur = (v.blur as f32 * s) as u32;
            }
        }
    }
    let scheme_color = |runtime: &VguiRuntime, name: &str, fallback: [u8; 4]| {
        let c = runtime
            .tracker_scheme
            .resolve_color(name)
            .unwrap_or(fallback);
        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
    };
    let menu_color = scheme_color(runtime, "MenuColor", [238, 174, 0, 255]);
    let armed_color = scheme_color(runtime, "ArmedMenuColor", [255, 186, 0, 255]);
    let blur_color = scheme_color(runtime, "BlurMenuColor", [255, 178, 67, 255]);
    let depressed_color = scheme_color(runtime, "DepressedMenuColor", [192, 186, 80, 255]);
    let measured = runtime.font_atlas.measure_text_scaled(
        &ctx,
        vfs,
        &tracker_fonts,
        "tracker",
        "MenuLarge",
        screen_h,
        label,
        scale_fonts,
    );
    let text_inset = (4.0 * s).trunc();
    let desired = Vec2::new(measured.x.max(40.0) + text_inset, pitch);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    // Tab does nothing here, but egui would let Enter click the widget it stops at.
    response.surrender_focus();
    let hovered = response.hovered();
    let lit = armed || (hovered && mouse_arms);
    let pressed = response.is_pointer_button_down_on();
    let text_rect = Rect::from_min_size(
        Pos2::new(
            rect.min.x + text_inset,
            // The drop shadow makes the font one pixel higher.
            rect.min.y + ((pitch - measured.y - 1.0) / 2.0).trunc(),
        ),
        measured,
    );
    let opts = VguiTextDrawOpts {
        align: TextAlignment::NorthWest,
        process_hotkey: false,
        proportional_scale: scale_fonts,
    };
    runtime.font_atlas.paint_text(
        ui.painter(),
        &ctx,
        vfs,
        &tracker_fonts,
        "tracker",
        "MenuLarge",
        screen_h,
        text_rect,
        label,
        menu_item_text_color(pressed, lit, menu_color, armed_color, depressed_color),
        opts,
    );
    if lit {
        // Additive glow: a colour without alpha adds onto what is under it. The font itself is
        // blurred (`MenuBlurLarge`: blur 5, additive); it lies over the text.
        // That font has no shadow, so it can sit a pixel lower than the text.
        let glow_top = rect.min.y + ((pitch - measured.y) / 2.0).trunc();
        let glow_rect = text_rect.translate(Vec2::new(0.0, glow_top - text_rect.min.y));
        let glow =
            Color32::from_rgba_premultiplied(blur_color.r(), blur_color.g(), blur_color.b(), 0);
        runtime.font_atlas.paint_text(
            ui.painter(),
            &ctx,
            vfs,
            &tracker_fonts,
            "tracker",
            "MenuBlurLarge",
            screen_h,
            glow_rect,
            label,
            glow,
            opts,
        );
    }
    (response.clicked(), hovered)
}

/// What a row says. Without the texts of the game, as in a browser before it was given the folder,
/// the menu has words of its own.
fn words<'a>(loc: Option<&'a LocalizationTable>, label: &'a str) -> &'a str {
    let text = loc.map_or(label, |l| l.resolve(label));
    match text.strip_prefix("#GameUI_GameMenu_") {
        Some("ResumeGame") => "Resume game",
        Some("Disconnect") => "Disconnect",
        Some("PlayerList") => "Player list",
        Some("NewGame") => "New game",
        Some("FindServers") => "Find servers",
        Some("Options") => "Options",
        Some("Quit") => "Quit",
        _ => text,
    }
}

/// The menu when `resource/GameMenu.res` is missing (stock entries, same order).
fn fallback_game_menu() -> Vec<GameMenuEntry> {
    let e = |label: &str, command: &str, only_in_game: bool| GameMenuEntry {
        label: label.to_string(),
        command: command.to_string(),
        only_in_game,
        not_single: false,
        not_multi: false,
    };
    vec![
        e("#GameUI_GameMenu_ResumeGame", "ResumeGame", true),
        e("#GameUI_GameMenu_Disconnect", "Disconnect", true),
        e("#GameUI_GameMenu_PlayerList", "OpenPlayerListDialog", true),
        e("", "", true),
        e(
            "#GameUI_GameMenu_NewGame",
            "OpenCreateMultiplayerGameDialog",
            false,
        ),
        e("#GameUI_GameMenu_FindServers", "OpenServerBrowser", false),
        e("#GameUI_GameMenu_Options", "OpenOptionsDialog", false),
        e("#GameUI_GameMenu_Quit", "Quit", false),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const RETAIL_GAME_MENU: &str = r##"
    "GameMenu"
    {
        "1" { "label" "#GameUI_GameMenu_ResumeGame" "command" "ResumeGame" "OnlyInGame" "1" }
        "2" { "label" "#GameUI_GameMenu_Disconnect" "command" "Disconnect" "OnlyInGame" "1" "notsingle" "1" }
        "4" { "label" "#GameUI_GameMenu_PlayerList" "command" "OpenPlayerListDialog" "OnlyInGame" "1" "notsingle" "1" }
        "9" { "label" "#GameUI_GameMenu_NewGame" "command" "OpenCreateMultiplayerGameDialog" }
        "12" { "label" "#GameUI_GameMenu_Quit" "command" "Quit" }
    }
    "##;

    #[test]
    fn every_row_has_words_without_the_files_of_the_game() {
        for entry in fallback_game_menu() {
            let text = words(None, &entry.label);
            assert!(!text.starts_with('#'), "{text}");
        }
        assert_eq!(words(None, "#GameUI_Other"), "#GameUI_Other");
    }

    #[test]
    fn gap_166_quit_row_raises_the_confirmation_prompt_not_an_immediate_quit() {
        let mut ui = MainMenuUi::default();
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut out = MenuCommands {
            actions: Vec::new(),
            open_options: false,
            open_player_list: false,
            open_demo_player: false,
            resume_game: false,
        };
        ui.dispatch_game_menu_command("Quit", &mut cvars, &mut out);
        assert_eq!(out.actions, vec![EngineAction::QuitPrompt]);
        ui.dispatch_game_menu_command("Disconnect", &mut cvars, &mut out);
        ui.dispatch_game_menu_command("OpenPlayerListDialog", &mut cvars, &mut out);
        assert_eq!(out.actions.last(), Some(&EngineAction::Disconnect));
        assert!(out.open_player_list);
    }

    #[test]
    fn gap_166_notsingle_rows_follow_the_in_game_state() {
        let entries = GameMenuEntry::parse(RETAIL_GAME_MENU);
        let cmds = |in_game: bool| -> Vec<&str> {
            entries
                .iter()
                .filter(|e| game_menu_entry_visible(e, in_game))
                .map(|e| e.command.as_str())
                .collect()
        };
        assert_eq!(
            cmds(true),
            [
                "ResumeGame",
                "Disconnect",
                "OpenPlayerListDialog",
                "OpenCreateMultiplayerGameDialog",
                "Quit"
            ]
        );
        assert_eq!(cmds(false), ["OpenCreateMultiplayerGameDialog", "Quit"]);
        // `notsingle` alone (without OnlyInGame) hides outside a multiplayer game, `notmulti`
        // hides inside one.
        let only_single = GameMenuEntry {
            label: String::new(),
            command: "x".into(),
            only_in_game: false,
            not_single: true,
            not_multi: false,
        };
        assert!(!game_menu_entry_visible(&only_single, false));
        assert!(game_menu_entry_visible(&only_single, true));
        let only_multi = GameMenuEntry {
            not_single: false,
            not_multi: true,
            ..only_single
        };
        assert!(game_menu_entry_visible(&only_multi, false));
        assert!(!game_menu_entry_visible(&only_multi, true));
    }

    #[test]
    fn gap_166_pressed_row_uses_depressed_menu_color() {
        let m = Color32::from_rgb(200, 200, 200);
        let a = Color32::from_rgb(255, 255, 255);
        let d = Color32::from_rgb(192, 186, 80);
        assert_eq!(menu_item_text_color(true, true, m, a, d), d);
        assert_eq!(menu_item_text_color(false, true, m, a, d), a);
        assert_eq!(menu_item_text_color(false, false, m, a, d), m);
    }

    /// One headless frame of the New Game dialog (1280x720 so the UI scale is exactly 1).
    fn new_game_frame(
        ctx: &egui::Context,
        ui: &mut MainMenuUi,
        rt: &mut VguiRuntime,
        cvars: &mut CVarRegistry,
        events: Vec<egui::Event>,
    ) {
        let maps = vec!["de_dust2".to_string()];
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |egui_ui| {
            let _ = ui.show(
                egui_ui.ctx(),
                rt,
                cvars,
                &MainMenuRenderCtx {
                    vfs: None,
                    loc: None,
                    available_maps: &maps,
                    in_game: false,
                    background: None,
                    steam_icon: None,
                    palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                    has_keys: true,
                    loading: false,
                },
            );
        });
        out.textures_delta.clear();
    }

    /// Clicks at `(x, y)` of a page of the New Game dialog.
    fn click_page(
        ctx: &egui::Context,
        ui: &mut MainMenuUi,
        rt: &mut VguiRuntime,
        cvars: &mut CVarRegistry,
        x: f32,
        y: f32,
    ) {
        let pos = Pos2::new(416.0 + 5.0 + x, 130.0 + 55.0 + y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        new_game_frame(ctx, ui, rt, cvars, vec![egui::Event::PointerMoved(pos)]);
        new_game_frame(ctx, ui, rt, cvars, vec![button(true)]);
        new_game_frame(ctx, ui, rt, cvars, vec![button(false)]);
    }

    /// While the client connects, and under the window with an error, only the picture is shown,
    /// also when the menu itself is closed.
    #[test]
    fn a_loading_game_shows_the_picture_without_the_menu() {
        let ctx = egui::Context::default();
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut shapes = |visible: bool, loading: bool| {
            let mut ui = MainMenuUi {
                visible,
                ..Default::default()
            };
            let mut drawn = 0;
            for _ in 0..3 {
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |egui_ui| {
                    let m = MainMenuRenderCtx {
                        vfs: None,
                        loc: None,
                        available_maps: &[],
                        in_game: loading,
                        background: None,
                        steam_icon: None,
                        palette: VguiPalette::from(cs_assets::scheme::VguiColors::default()),
                        has_keys: true,
                        loading,
                    };
                    let _ = ui.show(egui_ui.ctx(), &mut rt, &mut cvars, &m);
                });
                out.textures_delta.clear();
                drawn = out.shapes.len();
            }
            drawn
        };
        assert_eq!(shapes(false, false), 0);
        assert_eq!(shapes(false, true), 1);
        assert_eq!(shapes(true, true), 1);
        assert!(shapes(true, false) > 1);
    }

    #[test]
    fn menu_rows_come_up_one_by_one_when_the_menu_opens() {
        // Read from the original while Escape was pressed: 8 entries, the last one after 0.04 s,
        // the first after 0.32 s, and at 0.34 s the first one is armed.
        let mut roll = RowRoll::default();
        let mut at = |open, in_game, now| roll.step(open, in_game, now, 8);
        assert_eq!(
            at(false, true, 0.0),
            (0, false),
            "joined with the menu closed"
        );
        assert_eq!(at(true, true, 5.0), (8, true));
        assert_eq!(at(true, true, 5.039), (8, true));
        assert_eq!(at(true, true, 5.041), (7, true));
        assert_eq!(at(true, true, 5.161), (4, true));
        assert_eq!(at(true, true, 5.321), (0, true));
        assert_eq!(at(true, true, 5.341), (0, true));
        assert_eq!(at(true, true, 5.35), (0, false));
        assert_eq!(at(false, true, 6.0), (0, false));
        // The game ends and the menu opens: 0.25 s without any entry come first.
        assert_eq!(at(true, false, 7.0), (8, true));
        assert_eq!(at(true, false, 7.24), (8, true));
        assert_eq!(at(true, false, 7.27), (8, true));
        assert_eq!(at(true, false, 7.29), (7, true));
        assert_eq!(at(true, false, 7.6), (0, true));
        assert_eq!(at(true, false, 7.7), (0, false));
    }

    #[test]
    fn the_arrow_keys_and_enter_work_the_menu() {
        let ctx = egui::Context::default();
        let mut ui = MainMenuUi::default();
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut frame = |ui: &mut MainMenuUi, key: Option<egui::Key>| {
            let event = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let events = key.map(event).into_iter().collect();
            new_game_frame(&ctx, ui, &mut rt, &mut cvars, events);
        };
        while ui.armed_item.is_none() {
            frame(&mut ui, None);
        }
        let label = |ui: &MainMenuUi| fallback_game_menu()[ui.armed_item.unwrap()].label.clone();
        let mut seen = vec![label(&ui)];
        for key in [
            egui::Key::ArrowDown,
            egui::Key::ArrowUp,
            egui::Key::ArrowUp,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
            egui::Key::ArrowDown,
            egui::Key::Tab,
        ] {
            frame(&mut ui, Some(key));
            seen.push(label(&ui));
        }
        let [new, find, options, quit] = ["NewGame", "FindServers", "Options", "Quit"]
            .map(|name| format!("#GameUI_GameMenu_{name}"));
        assert_eq!(
            seen,
            [&new, &find, &new, &quit, &options, &quit, &new, &new].map(String::clone)
        );
        assert!(!ui.new_game_open);
        frame(&mut ui, Some(egui::Key::Enter));
        assert!(ui.new_game_open);
        // The window that came up has the keys now.
        frame(&mut ui, Some(egui::Key::ArrowDown));
        assert_eq!(label(&ui), new);
    }

    #[test]
    fn only_menu_rows_and_opening_windows_make_a_sound() {
        let ctx = egui::Context::default();
        let mut ui = MainMenuUi::default();
        let mut rt = VguiRuntime::new();
        let mut cvars = CVarRegistry::new_with_defaults();
        new_game_frame(&ctx, &mut ui, &mut rt, &mut cvars, Vec::new());
        let rows = (0..720).step_by(6).map(|y| Pos2::new(130.0, y as f32));
        for pos in rows {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            new_game_frame(
                &ctx,
                &mut ui,
                &mut rt,
                &mut cvars,
                vec![egui::Event::PointerMoved(pos)],
            );
            new_game_frame(&ctx, &mut ui, &mut rt, &mut cvars, vec![button(true)]);
            assert_eq!(rt.take_ui_sounds(), [], "pointing and pressing are silent");
            new_game_frame(&ctx, &mut ui, &mut rt, &mut cvars, vec![button(false)]);
            if ui.new_game_open {
                break;
            }
            rt.take_ui_sounds();
        }
        assert!(ui.new_game_open, "no row opened the new game window");
        assert_eq!(
            rt.take_ui_sounds(),
            [VguiUiSound::MenuItem, VguiUiSound::DialogOpen]
        );
        // Everything inside the window is silent: tabs, check boxes, lists.
        for x in [30.0, 130.0, 230.0] {
            for y in (-20..240).step_by(20) {
                click_page(&ctx, &mut ui, &mut rt, &mut cvars, x, y as f32);
            }
        }
        assert_eq!(rt.take_ui_sounds(), []);
    }
}
