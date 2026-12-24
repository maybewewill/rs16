//! `.res` / `.scr`-driven Valve VGUI2 screens & dialogs for CS 1.6.

pub mod buy_team_class;
pub mod command_menu;
pub mod dialogs;
pub mod motd;
pub mod server_browser;
pub mod server_browser_store;
pub mod spectator;

pub use buy_team_class::{
    Belongings, BuyClassTeamMenuUi, BuyGridCtx, BuyGridLook, BuyMenuRenderCtx, GridBind,
    VguiMenuKind, grid_bind, text_menu_number,
};
pub use command_menu::CommandMenuUi;
pub use dialogs::{
    DemoPlayerUi, DemoTransportState, DemoUiAction, DialogRenderCtx, DisconnectErrorDialog,
    LoadingDialogUi, PlayerListDialogUi, ServerPasswordUi, decode_voice_ban_file,
    encode_voice_ban_file, player_voice_id, voice_ban_lines,
};
pub use motd::{MotdRenderCtx, MotdVguiUi};
pub use server_browser::{
    ServerBrowserEntry, ServerBrowserRenderCtx, ServerBrowserTab, ServerBrowserUi, ServerFilter,
};
pub use spectator::{
    InsetBox, LineLook, SpecSidebarPlayer, SpectatorMode, SpectatorRenderCtx, SpectatorTarget,
    SpectatorVguiUi, collect_spec_sidebar_players,
};
