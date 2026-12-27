//! Project automation tasks run via `cargo xtask`.

#[cfg(feature = "gpu")]
pub mod bench;
pub mod docs;
pub mod map_damage;
pub mod mods_hub_gen;
pub mod parity;
pub mod site;
pub mod syntax_hl;
#[cfg(feature = "gpu")]
pub mod visual_diff;
