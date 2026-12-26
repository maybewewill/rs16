//! Deterministic WebAssembly modding host (`wasmi`), pre/post `GameDll`/`EngineApi` & ReAPI
//! hook chains, sandboxed server/client host natives (ABI v1 & v2), WASI preview1 shims,
//! paginated `MenuManager`, multilingual `LangCatalog`, RBAC `AdminRegistry`, polyglot `RpcBus`,
//! `nvault` + $O(\log N)$ `LeaderboardStore`, capability-gated webhooks, `.csmod` package loader,
//! and SHA-256 verified auto-download for `cs16-rs`.
//!
//! Zero `unsafe`: works identically on native server/client builds and `wasm32-unknown-unknown`.

pub mod admins;
pub mod amxx_import;
pub mod client_host;
mod compiled;
pub mod crash_dump;
#[cfg(not(target_arch = "wasm32"))]
pub mod data_dir;
mod game_files;
pub mod hookchain;
pub mod lang;
pub mod live;
pub mod map_places;
pub mod menu;
pub mod natives;
mod own_models;
pub mod package;
pub mod places;
mod plugin_files;
pub mod rpc;
pub mod runtime;
mod screen;
pub mod server_host;
pub mod storage;
pub mod transfer;
pub mod view;
pub mod webhook;

pub use admins::{AdminFlags, AdminRegistry};
pub use client_host::{ClientModHost, ClientModStatus};
#[cfg(not(target_arch = "wasm32"))]
pub use data_dir::DataDirStorage;
pub use lang::{LANG_PLAYER, LANG_SERVER, LangCatalog};
pub use menu::{MenuManager, MenuSelectOutcome, RenderedMenu};
pub use own_models::{OWN_MODELS_ID, own_models};
pub use package::{
    LoadedPackage, PackageError, discover_packages, load_package_csmod, load_package_dir,
};
pub use rpc::RpcBus;
pub use runtime::{
    ModCallOutcome, ModInstance, ModRuntime, PythonModRuntime, RuntimeError, WasmiRuntime,
};
pub use server_host::{
    CONSOLE_ID, ModInfo, ModStatus, ModdedGame, PluginResmon, PythonLines, RunningMod,
    ServerModHost, TEST_FILE, is_python_manifest,
};
pub use storage::{LeaderboardEntry, LeaderboardStore, NVaultStore};
pub use transfer::{
    ApprovalPolicy, ClientModTransfer, PendingHttpHostApproval, PendingModApproval, TransferError,
};
pub use webhook::WebhookClient;

/// Compiles a WebAssembly Text (`.wat`) module into a binary `.wasm` payload.
pub fn compile_wat_to_wasm(wat_src: &str) -> Result<Vec<u8>, String> {
    wat::parse_str(wat_src).map_err(|e| format!("wat compile error: {e}"))
}
