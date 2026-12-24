//! The windows a server opens (`VGUIMenu`, `MOTD`): one after the other, and the keys they take
//! before the rest of the game (client.dll `CounterStrikeViewport`).

use cs_assets::scheme::LocalizationTable;
use cs_clientcore::hud::HudState;
use cs_vfs::Vfs;

use super::{BuyClassTeamMenuUi, MotdVguiUi, VguiMenuKind};

pub struct ServerWindowCtx<'a> {
    pub vfs: Option<&'a Vfs>,
    pub loc: Option<&'a LocalizationTable>,
    pub map: &'a str,
    pub is_ct: bool,
    /// `_vgui_menus`: off, the menus are lines of text.
    pub vgui_menus: bool,
}

/// Shows the window whose turn it is and takes away one the HUD has closed. Returns whether the
/// buy menu opened.
pub fn follow_server_windows(
    hud: &mut HudState,
    motd: &mut MotdVguiUi,
    menus: &mut BuyClassTeamMenuUi,
    c: &ServerWindowCtx<'_>,
) -> bool {
    let mut kind = None;
    // A number no window has does not keep the others waiting.
    while let Some(menu) = &hud.vgui_menu {
        kind = VguiMenuKind::from_vgui_menu_id(menu.menu_id, &menu.name);
        if kind.is_some() || MotdVguiUi::shows(menu.menu_id) {
            break;
        }
        hud.close_vgui_menu();
    }
    motd.follow(hud, c.vfs, c.loc, c.map);
    let kind = kind.filter(|_| hud.vgui_menu.is_some());
    menus.follow(kind.filter(|_| c.vgui_menus), c.is_ct, c.vgui_menus)
}

/// What a key does to the window that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKey {
    /// The scoreboard takes the place of the window for as long as the key is held.
    Scores,
    /// The window closes and the server gets this command.
    Command(&'static str),
    Nothing,
}

/// The key `name` with the bind `bind` over the open window; `None` when the window treats it like
/// any other key (client.dll 0x100b1f00, 0x100ad8d0, 0x100b28f0, 0x1007c0a0).
pub fn window_key(
    motd: &MotdVguiUi,
    menus: &BuyClassTeamMenuUi,
    name: &str,
    bind: Option<&str>,
) -> Option<WindowKey> {
    let page = menus.active_res.as_deref().unwrap_or_default();
    let page = page.to_ascii_lowercase();
    let (team, class) = (page.contains("teammenu"), page.contains("classmenu"));
    let text = motd.plain_text().is_some();
    let bound = |command: &str| bind.is_some_and(|b| b.trim().eq_ignore_ascii_case(command));
    let pad_enter = name == "kp_enter";
    if !motd.open && page.is_empty() {
        None
    } else if text || !(motd.open || team || class) {
        pad_enter.then_some(WindowKey::Nothing)
    } else if bound("+showscores") {
        Some(WindowKey::Scores)
    } else if motd.open {
        None
    } else if team && (pad_enter || bound("+jump")) {
        Some(WindowKey::Command("jointeam 5"))
    } else {
        (class && pad_enter).then_some(WindowKey::Command("joinclass 6"))
    }
}
