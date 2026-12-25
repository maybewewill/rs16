//! `.res`-driven CS 1.6 black-and-orange VGUI2 MOTD viewer
//! (`Resource/UI/BackgroundPanel.res` + `Resource/UI/MOTD.res` + `ClientScheme.res`).

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_res::{ControlKind, TextAlignment, VguiCoordMode};
use cs_clientcore::hud::HudState;
use cs_vfs::Vfs;
use egui::{Color32, Key, Pos2, Rect, Vec2};

use crate::ui::SizedArea;
use crate::ui::vgui2::font_atlas::VguiTextDrawOpts;
use crate::ui::vgui2::runtime::{modal_backdrop, scheme_color_or};
use crate::ui::vgui2::{
    HtmlBarColors, HtmlDoc, HtmlView, VguiRuntime, parse_html_page, show_html_page,
};

/// A clicked MOTD `<a href>` target that is safe to hand to the OS browser: `http`/`https`
/// only, no whitespace or control characters (so it cannot smuggle extra arguments).
pub fn external_http_url(url: &str) -> Option<String> {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))?;
    if rest.is_empty()
        || u.chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"')
    {
        return None;
    }
    Some(u.to_string())
}

/// The title of the window with a message: the name that the server had when the window opened, not
/// the `<title>` of the page (client.dll `0x100aa640`, `0x100b6e40`).
fn window_title(name: &str) -> String {
    let mut end = name.len().min(MAX_TITLE);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = &name[..end];
    if name.is_empty() { "Half-Life" } else { name }.to_string()
}

#[cfg(test)]
mod gap_282_tests {
    use super::{external_http_url, window_title};

    #[test]
    fn the_title_is_cut_like_the_original_cuts_it() {
        let long = "Rules of this server, a long title that has to stop";
        assert_eq!(window_title(long), "Rules of this server, a long ti");
        assert_eq!(window_title(""), "Half-Life");
        assert_eq!(window_title(&"é".repeat(20)), "é".repeat(15));
    }

    #[test]
    fn gap_282_only_plain_http_links_are_opened() {
        assert_eq!(
            external_http_url(" https://www.counter-strike.net/x?a=1&b=2 ").as_deref(),
            Some("https://www.counter-strike.net/x?a=1&b=2")
        );
        assert!(external_http_url("HTTP://example.com").is_some());
        for bad in [
            "file:///c:/windows/system32/calc.exe",
            "javascript:alert(1)",
            "steam://run/10",
            "http://",
            "http://a b",
            "http://x\"--flag",
            "ftp://example.com",
        ] {
            assert!(external_http_url(bad).is_none(), "{bad}");
        }
    }
}

/// The windows of `VGUIMenu` that are not menus.
pub const WINDOW_BRIEFING: u8 = 4;
pub const WINDOW_MOTD: u8 = 5;
pub const WINDOW_SPECTATOR_HELP: u8 = 9;

/// The bytes of a title that the window keeps (client.dll `0x100aa640`).
const MAX_TITLE: usize = 31;

pub struct MotdRenderCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub hostname: &'a str,
}

#[derive(Default)]
pub struct MotdVguiUi {
    pub open: bool,
    /// The number of the server's window that is shown.
    number: Option<u8>,
    /// The window shows this text instead of the message of the day.
    text: Option<String>,
    /// The name that the server gave the message; without one the name of the server counts.
    title: Option<String>,
    scroll_y: f32,
    /// How the window shows its page; the next message starts with the same bars.
    page_view: HtmlView,
    parsed: HtmlDoc,
    pub last_clicked_url: Option<String>,
}

impl MotdVguiUi {
    /// Opens the window with the message of the day `raw`. One that comes while the window is open
    /// is not shown.
    pub fn open_motd(&mut self, raw: &str) {
        self.open = true;
        self.text = None;
        self.title = None;
        self.page_view.restart();
        // The original opens a message that is only an address in its browser. Here it is a link,
        // as nothing is loaded without a click.
        self.parsed = match external_http_url(raw) {
            Some(url) => {
                let url = url.replace('&', "&amp;").replace('<', "&lt;");
                parse_html_page(&format!("<a href=\"{url}\">{url}</a>"))
            }
            None => parse_html_page(raw),
        };
    }

    /// Opens the plain window with `text`, a translation name or the text itself.
    pub fn open_text(&mut self, text: &str, loc: Option<&LocalizationTable>) {
        let text = match loc {
            Some(l) if text.starts_with('#') => l.resolve(text),
            _ => text,
        };
        self.open = true;
        self.text = Some(text.to_string());
        self.scroll_y = 0.0;
    }

    /// The help for spectators (client.dll `0x10058320`).
    pub fn open_spectator_help(&mut self, loc: Option<&LocalizationTable>) {
        self.open_text("#Spec_Help_Text", loc);
    }

    /// The briefing of the map (`!MAPBRIEFING` of the command menu); without a text it is empty.
    pub fn open_briefing(&mut self, vfs: Option<&Vfs>, map: &str) {
        let text = vfs.and_then(|v| cs_assets::scheme::load_map_briefing(v, map));
        self.open_text(&text.unwrap_or_default(), None);
    }

    /// The numbers of `VGUIMenu` this window is for (client.dll `0x100aa640`).
    pub fn shows(number: u8) -> bool {
        matches!(
            number,
            WINDOW_BRIEFING | WINDOW_MOTD | WINDOW_SPECTATOR_HELP
        )
    }

    /// Shows what the HUD's open window is, when it is one of these.
    pub(super) fn follow(
        &mut self,
        hud: &HudState,
        vfs: Option<&Vfs>,
        loc: Option<&LocalizationTable>,
        map: &str,
    ) {
        let number = (hud.vgui_menu.as_ref())
            .map(|menu| menu.menu_id)
            .filter(|n| Self::shows(*n));
        if self.number == number {
            return;
        }
        match number {
            Some(WINDOW_BRIEFING) => self.open_briefing(vfs, map),
            Some(WINDOW_MOTD) => {
                self.open_motd(&hud.motd);
                self.title = Some(window_title(&hud.motd_title));
            }
            Some(_) => self.open_spectator_help(loc),
            None => self.open = false,
        }
        self.number = number;
    }

    /// Closes the window; the next one of the HUD's opens.
    pub fn close(&mut self, hud: Option<&mut HudState>) {
        self.open = false;
        let number = self.number.take();
        if let Some(hud) = hud
            && number.is_some()
            && hud.vgui_menu.as_ref().map(|menu| menu.menu_id) == number
        {
            hud.close_vgui_menu();
        }
    }

    /// The text of the plain window, when that is the one that is open.
    pub fn plain_text(&self) -> Option<&str> {
        self.text.as_deref().filter(|_| self.open)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runtime: &mut VguiRuntime,
        m: &MotdRenderCtx<'_>,
    ) -> bool {
        if !self.open {
            return false;
        }
        if let Some(text) = &self.text {
            let scroll_y = &mut self.scroll_y;
            let answered =
                super::text_window::show_text_window(ctx, runtime, m.vfs, m.loc, text, scroll_y);
            self.open = !answered;
            return answered;
        }
        if let Some(v) = m.vfs {
            runtime.load_res(v, "resource/UI/MOTD.res");
            runtime.load_res(v, "resource/UI/BackgroundPanel.res");
        }

        modal_backdrop(ctx, "cs16_motd_backdrop");

        let screen = ctx.content_rect();
        let screen_h = screen.height().round().max(480.0) as u32;
        let mut clicked_ok = ctx.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));

        egui::Area::new(egui::Id::unique("cs16_vgui_motd_panel"))
            // Retail shows a menu at once.
            .fade_in(false)
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show_sized(ctx, screen.size(), |ui| {
                ui.set_min_size(screen.size());
                let vp_rect = runtime.paint_background_panel(ctx, ui.painter(), screen, m.vfs, "");
                let vp = [
                    vp_rect.left(),
                    vp_rect.top(),
                    vp_rect.width(),
                    vp_rect.height(),
                ];
                let nodes = runtime.compute_layout_mode(
                    "resource/UI/MOTD.res",
                    vp,
                    VguiCoordMode::Proportional640,
                    m.loc,
                );

                let s = (vp_rect.height() / 480.0).max(0.5);
                let fallback_title = Rect::from_min_size(
                    Pos2::new(vp_rect.left() + 76.0 * s, vp_rect.top() + 22.0 * s),
                    Vec2::new(500.0 * s, 48.0 * s),
                );
                let fallback_msg = Rect::from_min_size(
                    Pos2::new(vp_rect.left() + 76.0 * s, vp_rect.top() + 116.0 * s),
                    Vec2::new(480.0 * s, 240.0 * s),
                );
                let fallback_ok = Rect::from_min_size(
                    Pos2::new(vp_rect.left() + 76.0 * s, vp_rect.top() + 364.0 * s),
                    Vec2::new(128.0 * s, 20.0 * s),
                );

                let mut title_rect = fallback_title;
                let mut res_title = None;
                let mut msg_rect = fallback_msg;
                let mut ok_rect = fallback_ok;
                let mut ok_label = m
                    .loc
                    .map(|l| l.resolve("#Cstrike_OK").to_string())
                    .filter(|s| !s.starts_with('#'))
                    .unwrap_or_else(|| "OK".to_string());

                for n in &nodes {
                    if !n.visible {
                        continue;
                    }
                    let r = Rect::from_min_size(
                        Pos2::new(n.rect[0], n.rect[1]),
                        Vec2::new(n.rect[2], n.rect[3]),
                    );
                    if n.field_name.eq_ignore_ascii_case("serverName") {
                        title_rect = r;
                        if !n.label.is_empty() {
                            res_title = Some(n.label.clone());
                        }
                    } else if n.field_name.eq_ignore_ascii_case("message")
                        || matches!(n.kind, ControlKind::Html)
                    {
                        msg_rect = r;
                    } else if n.field_name.eq_ignore_ascii_case("ok")
                        || matches!(n.kind, ControlKind::Button)
                    {
                        ok_rect = r;
                        if !n.label.is_empty() && !n.label.starts_with('#') {
                            ok_label = n.label.clone();
                        }
                    }
                }

                let title_text = match &self.title {
                    Some(title) => title.clone(),
                    None if !m.hostname.is_empty() => m.hostname.to_string(),
                    None => res_title.unwrap_or_else(|| "Counter-Strike 1.6 Server".to_string()),
                };
                let title_col = scheme_color_or(
                    &runtime.client_scheme,
                    "TitleText",
                    Color32::from_rgb(255, 174, 0),
                );
                let client_fonts = runtime.client_scheme.fonts.clone();
                runtime.font_atlas.paint_text(
                    ui.painter(),
                    ctx,
                    m.vfs,
                    &client_fonts,
                    "client",
                    "Title",
                    screen_h,
                    title_rect,
                    &title_text,
                    title_col,
                    VguiTextDrawOpts {
                        align: TextAlignment::West,
                        ..VguiTextDrawOpts::default()
                    },
                );

                let scheme = &runtime.client_scheme;
                let border = Color32::from_rgba_unmultiplied(188, 112, 0, 128);
                let colors = HtmlBarColors {
                    border: scheme_color_or(scheme, "BorderBright", border),
                    back: scheme_color_or(scheme, "ControlDarkBG", Color32::from_black_alpha(128)),
                };
                let view = &mut self.page_view;
                let clicked_url = show_html_page(ui, msg_rect, &self.parsed, m.vfs, colors, view);
                if let Some(url) = clicked_url {
                    self.last_clicked_url = Some(url);
                }

                if runtime
                    .draw_client_button(
                        ui,
                        ctx,
                        m.vfs,
                        "cs16_motd_ok_btn",
                        ok_rect,
                        &ok_label,
                        true,
                        true,
                        false,
                        "Default",
                        TextAlignment::Center,
                        screen_h,
                    )
                    .clicked()
                {
                    clicked_ok = true;
                }
            });

        if clicked_ok {
            self.open = false;
            return true;
        }
        false
    }
}
