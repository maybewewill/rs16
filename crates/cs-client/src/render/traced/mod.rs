//! Light traced from every lamp, the sun and the sky (`r_rtx 3`).
//!
//! `world` turns a map into triangles, materials and lamps, `accel` packs them for the graphics
//! card, `scene` puts them there and finds out how strong each lamp is, and `live` lights the
//! pictures of the running game with it.

pub mod accel;
#[cfg(test)]
mod glow_tests;
mod lamps;
pub mod live;
#[cfg(test)]
mod rest_tests;
pub mod scene;
#[cfg(test)]
mod shot_tests;
mod sun;
mod watch;
pub mod world;

/// The path tracer: all of the light, to fit the lamps.
const PATH_SHADER: &str = concat!(
    include_str!("../shaders/traced/common.wgsl"),
    include_str!("../shaders/traced/path.wgsl")
);

/// What the device needs so that the steps of the light can be timed.
pub(super) fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
    if watch::is_on() {
        adapter.features() & wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    }
}

const LIVE_SHADER: &str = concat!(
    include_str!("../shaders/traced/common.wgsl"),
    include_str!("../shaders/traced/near.wgsl"),
    include_str!("../shaders/traced/live.wgsl")
);
/// What draws instead of counting: the numbers of the triangles, and the finished picture.
const COMPOSE_SHADER: &str = concat!(
    include_str!("../shaders/traced/common.wgsl"),
    include_str!("../shaders/traced/near.wgsl"),
    include_str!("../shaders/traced/surface.wgsl"),
    include_str!("../shaders/traced/compose.wgsl")
);
