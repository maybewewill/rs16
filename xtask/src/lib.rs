//! Project automation tasks run via `cargo xtask`.

#[cfg(feature = "gpu")]
pub mod bench;
pub mod docs_gen;
pub(crate) mod docs_pages_v1;
pub mod map_damage;
pub mod mods_hub_gen;
pub mod parity;
pub mod syntax_hl;
#[cfg(feature = "gpu")]
pub mod visual_diff;
