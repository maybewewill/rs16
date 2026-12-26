//! `.res` / `.scr`-driven Valve VGUI2 screens & dialogs for CS 1.6.

pub mod buy_team_class;
pub mod command_menu;
pub mod dialogs;
pub mod menu_windows;
pub mod motd;
pub mod server_browser;
pub mod server_browser_store;
pub mod server_windows;
pub mod spectator;
mod spectator_menu;
mod text_window;

pub use buy_team_class::{
    Belongings, BuyClassTeamMenuUi, BuyGridCtx, BuyGridLook, BuyMenuRenderCtx, GridBind,
    VguiMenuKind, grid_bind, text_menu_number,
};
pub use command_menu::CommandMenuUi;
pub use dialogs::{
    DemoPlayerUi, DemoTransportState, DemoUiAction, DialogRenderCtx, DisconnectErrorDialog,
    LoadingDialogUi, PlayerListDialogUi, PlayerListSource, QuitQuestion, ServerPasswordUi,
    decode_voice_ban_file, encode_voice_ban_file, end_of_connection, map_not_loaded,
    player_voice_id, voice_ban_lines,
};
pub use menu_windows::{MenuWindow, MenuWindows};
pub use motd::{MotdRenderCtx, MotdVguiUi};
pub use server_browser::{
    ServerBrowserEntry, ServerBrowserRenderCtx, ServerBrowserTab, ServerBrowserUi, ServerFilter,
};
pub use server_windows::{ServerWindowCtx, WindowKey, follow_server_windows, window_key};
pub use spectator::{
    InsetBox, LineLook, SpecSidebarPlayer, SpectatorMode, SpectatorRenderCtx, SpectatorTarget,
    SpectatorVguiUi, collect_spec_sidebar_players,
};
