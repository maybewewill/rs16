//! Reusable `cs-client` rendering, camera, input, view, and VGUI2/HUD library modules
//! shared by both the native desktop client and `cs-web` (`wasm32-unknown-unknown`).

pub mod audio;
pub mod camera;
pub mod chase_camera;
pub mod console_host;
pub mod cvar_watch;
pub mod demo_files;
pub mod dev_overview;
pub mod grass;
#[cfg(not(target_arch = "wasm32"))]
pub mod http_dl;
pub mod hudtext;
pub mod input;
#[cfg(not(target_arch = "wasm32"))]
pub mod launcher;
pub mod local_servers;
pub mod movie;
pub mod overview;
pub mod own_spray;
pub mod pitch_drift;
pub(crate) mod player_sight;
pub mod render;
pub mod resource_files;
pub mod spectator_inset;
pub mod spectator_keys;
pub mod ui;
pub mod view;
pub mod view_effects;
pub mod weather;
#[cfg(not(target_arch = "wasm32"))]
pub mod window_events;
pub mod world_range;
