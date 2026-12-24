//! `dev_overview`: the map seen from straight above in parallel projection, as the authors of maps
//! make the pictures of the overview with it (hw.dll `0x101ad1c0`, `0x10245010`).

use cs_cvar::CVarRegistry;
use glam::{Mat4, Vec3, Vec4};

use crate::camera::Camera;

/// The height of the eye.
const EYE_Z: f32 = 16_000.0;

const IN_ATTACK: u16 = 1;
const IN_JUMP: u16 = 1 << 1;
const IN_DUCK: u16 = 1 << 2;
const IN_ATTACK2: u16 = 1 << 11;

/// What the player holds and what the picture is like.
#[derive(Debug, Clone, Copy)]
pub struct OverviewInput<'a> {
    pub map: &'a str,
    /// The box around all corners of the map.
    pub bounds: (Vec3, Vec3),
    /// Forward, side and up move of the last user command, and its buttons.
    pub walk: Vec3,
    pub buttons: u16,
    /// Width over height.
    pub aspect: f32,
}

/// Where the overview of a map stands.
#[derive(Debug, Clone, PartialEq)]
pub struct DevOverview {
    map: String,
    origin: Vec3,
    z_max: f32,
    z_min: f32,
    zoom: f32,
    rotated: bool,
}

impl DevOverview {
    /// The whole map (hw.dll `0x101ace50`).
    fn new(map: &str, (min, max): (Vec3, Vec3)) -> Self {
        let mut size = max - min;
        let rotated = size.y <= size.x;
        if rotated {
            size.y *= 1.3333;
        } else {
            size.x *= 1.3333;
        }
        Self {
            map: map.to_owned(),
            origin: (min + max) * 0.5,
            z_max: max.z + 1.0,
            z_min: min.z - 1.0,
            zoom: (8192.0 / size.y).min(8192.0 / size.x),
            rotated,
        }
    }

    /// The keys of the player move and scale it, once a picture.
    fn step(&mut self, walk: Vec3, buttons: u16) {
        let held = |bit: u16| if buttons & bit != 0 { 1.0 } else { 0.0 };
        self.origin.x -= walk.y * 0.007_812_5;
        self.origin.y -= walk.x * 0.007_812_5;
        if walk.z > 0.0 {
            self.z_max += 1.0;
        }
        if walk.z < 0.0 {
            self.z_max -= 1.0;
        }
        self.z_min += held(IN_JUMP) - held(IN_DUCK);
        self.zoom += 0.01 * (held(IN_ATTACK) - held(IN_ATTACK2));
    }

    fn camera(&self) -> Camera {
        Camera {
            position: self.origin.with_z(EYE_Z),
            pitch_deg: 90.0,
            yaw_deg: if self.rotated { 90.0 } else { 0.0 },
            roll_deg: 0.0,
        }
    }

    fn projection(&self, aspect: f32) -> Mat4 {
        let x = (4096.0 / self.zoom).trunc();
        let y = (4096.0 / (aspect * self.zoom)).trunc();
        let (near, far) = (EYE_Z - self.z_max, EYE_Z - self.z_min);
        let depth = 1.0 / (near - far);
        Mat4::from_cols(
            Vec4::new(1.0 / x, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 1.0 / y, 0.0, 0.0),
            Vec4::new(0.0, 0.0, depth, 0.0),
            Vec4::new(0.0, 0.0, near * depth, 1.0),
        )
    }

    fn line(&self) -> String {
        format!(
            " Overview: Zoom {:.2}, Map Origin ({:.2}, {:.2}, {:.2}), Z Min {:.2}, Z Max {:.2}, Rotated {}",
            self.zoom,
            self.origin.x,
            self.origin.y,
            self.origin.z,
            self.z_min,
            self.z_max,
            i32::from(self.rotated)
        )
    }
}

/// The camera and the projection of this picture while `dev_overview` is on, which takes
/// `sv_cheats` or HLTV. Below 2 it says in the console where it stands, in every picture.
pub fn frame(
    state: &mut Option<DevOverview>,
    cvars: &mut CVarRegistry,
    hltv: bool,
    input: &OverviewInput<'_>,
) -> Option<(Camera, Mat4)> {
    if state.as_ref().is_none_or(|s| s.map != input.map) {
        *state = Some(DevOverview::new(input.map, input.bounds));
    }
    let level = cvars.get_f32("dev_overview");
    if level == 0.0 || !(cvars.get_f32("sv_cheats") != 0.0 || hltv) {
        return None;
    }
    let overview = state.as_mut()?;
    overview.step(input.walk, input.buttons);
    if level < 2.0 {
        cvars.info(overview.line());
    }
    Some((overview.camera(), overview.projection(input.aspect)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (Vec3, Vec3) = (
        Vec3::new(-1000.0, -500.0, -100.0),
        Vec3::new(3000.0, 1500.0, 300.0),
    );

    fn input(walk: Vec3, buttons: u16) -> OverviewInput<'static> {
        OverviewInput {
            map: "a",
            bounds: WIDE,
            walk,
            buttons,
            aspect: 2.0,
        }
    }

    #[test]
    fn it_takes_cheats_and_starts_with_the_whole_map() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut state = None;
        let still = input(Vec3::ZERO, 0);
        assert!(frame(&mut state, &mut cvars, false, &still).is_none());
        cvars.set("dev_overview", "1");
        assert!(frame(&mut state, &mut cvars, false, &still).is_none());
        assert!(frame(&mut state, &mut cvars, true, &still).is_some());
        cvars.set("sv_cheats", "1");
        let (camera, projection) = frame(&mut state, &mut cvars, false, &still).expect("overview");
        assert_eq!(camera.position, Vec3::new(1000.0, 500.0, EYE_Z));
        assert_eq!((camera.pitch_deg, camera.yaw_deg), (90.0, 90.0));
        assert_eq!(
            state.as_ref().expect("state").line(),
            " Overview: Zoom 2.05, Map Origin (1000.00, 500.00, 100.00), Z Min -101.00, \
             Z Max 301.00, Rotated 1"
        );
        // The highest corner is just behind the near plane, 2000 units are the half width.
        let seen =
            (projection * camera.view_matrix()).project_point3(Vec3::new(1000.0, 500.0, 300.0));
        assert!(seen.truncate().length() < 1e-3, "{seen}");
        assert!((0.0..0.01).contains(&seen.z), "{seen}");
        let edge =
            (projection * camera.view_matrix()).project_point3(Vec3::new(1000.0, 2500.0, 0.0));
        assert!(
            (edge.y.abs().max(edge.x.abs()) - 2.0).abs() < 0.01,
            "{edge}"
        );
    }

    #[test]
    fn the_keys_move_and_scale_it_until_the_next_map() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("sv_cheats", "1");
        cvars.set("dev_overview", "2");
        let mut state = None;
        let keys = input(Vec3::new(128.0, -256.0, 1.0), IN_JUMP | IN_ATTACK);
        let logged = cvars.log_count();
        let (camera, _) = frame(&mut state, &mut cvars, false, &keys).expect("overview");
        assert_eq!(cvars.log_count(), logged, "2 says nothing");
        assert_eq!(camera.position, Vec3::new(1002.0, 499.0, EYE_Z));
        let mut moved = DevOverview::new("a", WIDE);
        moved.origin = Vec3::new(1002.0, 499.0, 100.0);
        moved.z_max += 1.0;
        moved.z_min += 1.0;
        moved.zoom += 0.01;
        assert_eq!(state, Some(moved));
        let keys = input(Vec3::new(-128.0, 256.0, -1.0), IN_DUCK | IN_ATTACK2);
        frame(&mut state, &mut cvars, false, &keys);
        assert_eq!(state, Some(DevOverview::new("a", WIDE)));

        let tall = (Vec3::ZERO, Vec3::new(100.0, 4096.0, 10.0));
        let next = OverviewInput {
            map: "b",
            bounds: tall,
            ..input(Vec3::ZERO, 0)
        };
        let (camera, _) = frame(&mut state, &mut cvars, false, &next).expect("overview");
        assert_eq!(camera.yaw_deg, 0.0);
        assert_eq!(state.expect("state").zoom, 2.0);
    }
}
