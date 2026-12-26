//! Pure-Rust AMX Mod X (`.amxx`) container loader, Pawn 3.2 bytecode VM, and Counter-Strike
//! 1.6 plugin runtime.
//!
//! Zero `unsafe` (`#![forbid(unsafe_code)]`) and compatible with `wasm32-unknown-unknown`.
//! Ported from AMX Mod X GPL-3 sources (`amxxfile.h`, `amxx_loader.cpp`, `amx.h`, `amx.cpp`,
//! `CPlugin.cpp`).

pub mod amxxfile;
pub mod camera;
mod chat;
mod client_cvars;
mod clients;
mod commands;
mod containers;
mod cstrike;
pub mod csx;
mod cvars;
mod debug;
mod engine;
pub mod entities;
mod entvars;
mod events;
pub mod fakemeta;
/// The clock of the server and its time zone, as AMXX plugins read it.
pub mod clock {
    pub use crate::files::{format_time, local_time, parse_time, unix_now};
}
mod files;
mod format;
mod forwards;
mod gameconfig;
mod gamedata;
mod globals;
pub mod ham;
mod hashes;
mod hud;
mod items;
mod json;
mod lifecycle;
mod logevents;
mod menus;
pub mod messages;
pub mod models;
pub mod natives;
pub mod natives_modules;
mod pdata;
mod players;
mod plugins;
mod regex;
pub mod runtime;
mod shared;
mod sorting;
mod strings;
mod structs;
pub mod subject;
pub mod table;
mod tasks;
mod textparse;
pub mod vm;

pub use amxxfile::AmxError;
pub use chat::client_print;
pub use clients::aim;
pub use cstrike::{armoury, set_armoury, set_plant, set_zoom, zoom_of};
pub use csx::map_objectives;
pub use cvars::{TOO_HIGH, TOO_LOW, change_cvar_flags};
pub use fakemeta::fm_forward::{FM_EMIT_SOUND, FM_SET_MODEL};
pub use fakemeta::{FMRES_HANDLED, FMRES_IGNORED, FMRES_OVERRIDE, FMRES_SUPERCEDE};
pub use files::AmxxFs;
pub use forwards::StructForwards;
pub use hashes::{HASHES, hash_by_name};
pub use items::{NamedItem, item, item_named};
pub use logevents::log_parts;
pub use messages::{
    ARG_ANGLE, ARG_BYTE, ARG_CHAR, ARG_COORD, ARG_ENTITY, ARG_LONG, ARG_SHORT, ARG_STRING,
    AmxxMsgArg, BLOCK_NOT, BLOCK_ONCE, BLOCK_SET, MSG_ALL, MSG_BROADCAST, MSG_INIT, MSG_ONE,
    MSG_ONE_UNRELIABLE, MSG_PAS, MSG_PAS_R, MSG_PVS, MSG_PVS_R, MSG_SPEC, PendingAmxxEvent,
    is_own_message, message_number,
};
pub use natives::{
    AmxxCsHooks, AmxxExternalRpc, CMD_CID_BASE, CsxPlayerStats, HAM_HANDLED, HAM_IGNORED,
    HAM_LAST_ENTRY, HAM_OVERRIDE, HAM_SUPERCEDE, HamFunction, HudMessageStyle, MENU_EXIT,
    NoCsHooks, PLUGIN_CONTINUE, PLUGIN_HANDLED, reapi_member,
};
pub use natives_modules::{
    WEAPON_ENT_BASE, decode_weapon_ent, encode_packed_weapon, encode_weapon_ent,
};
pub use regex::{Pattern, Places};
pub use runtime::{AmxxGame, AmxxPlugin, AmxxPluginResmon, AmxxRuntime, PluginStatus};
pub use vm::PawnVm;
