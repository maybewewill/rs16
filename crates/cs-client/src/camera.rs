//! GoldSrc right-handed Z-up camera with exact CS 1.6 mouse sensitivity math (`m_yaw = 0.022`).

use cs_pm::pm::math::angle_vectors;
use glam::{Mat4, Vec3};

#[derive(Debug, Clone)]
pub struct Camera {
    pub position: Vec3,
    /// Horizontal look angle in degrees (0 = +X, 90 = +Y, CCW around +Z).
    pub yaw_deg: f32,
    /// Vertical look angle in degrees (-89 = up, +89 = down, matching GoldSrc pitch).
    pub pitch_deg: f32,
    /// Roll of the view (the punch angle's roll), degrees.
    pub roll_deg: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 64.0),
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        }
    }
}

impl Camera {
    pub fn forward(&self) -> Vec3 {
        angle_vectors(Vec3::new(self.pitch_deg, self.yaw_deg, 0.0)).0
    }

    /// The up vector of the view, good past straight up and down: the punch angle can carry the
    /// pitch beyond 90 degrees.
    fn view_up(&self) -> Vec3 {
        let finite = |deg: f32| if deg.is_finite() { deg } else { 0.0 };
        let angles = Vec3::new(self.pitch_deg, self.yaw_deg, self.roll_deg);
        angle_vectors(angles.map(finite)).2
    }

    /// The right vector of a view that is not rolled: it is level.
    pub fn right(&self) -> Vec3 {
        angle_vectors(Vec3::new(0.0, self.yaw_deg, 0.0)).1
    }

    /// Apply raw mouse delta using exact GoldSrc `sensitivity * m_yaw / m_pitch` degrees per count.
    pub fn apply_mouse_delta(
        &mut self,
        dx: f32,
        dy: f32,
        sensitivity: f32,
        m_yaw: f32,
        m_pitch: f32,
    ) {
        self.apply_mouse_delta_clamped(dx, dy, sensitivity, m_yaw, m_pitch, 89.0, 89.0);
    }

    /// Apply raw mouse delta with configurable `cl_pitchup` and `cl_pitchdown` limits.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_mouse_delta_clamped(
        &mut self,
        dx: f32,
        dy: f32,
        sensitivity: f32,
        m_yaw: f32,
        m_pitch: f32,
        pitch_up: f32,
        pitch_down: f32,
    ) {
        if !(dx.is_finite()
            && dy.is_finite()
            && sensitivity.is_finite()
            && m_yaw.is_finite()
            && m_pitch.is_finite())
        {
            return;
        }
        self.turn(
            dx * sensitivity * m_yaw,
            dy * sensitivity * m_pitch,
            pitch_up,
            pitch_down,
        );
        self.yaw_deg = self.yaw_deg.rem_euclid(360.0);
    }

    /// Turns right by `right` and down by `down` degrees, pitch limited to `cl_pitchup` and
    /// `cl_pitchdown`. The yaw may leave 0..360: retail wraps it when it puts it on the grid
    /// ([`Camera::snap_yaw_to_grid`]) in the next frame, and wrapping it before would move it by
    /// one grid step.
    pub fn turn(&mut self, right: f32, down: f32, pitch_up: f32, pitch_down: f32) {
        if !(right.is_finite() && down.is_finite()) {
            return;
        }
        let max_up = if pitch_up.is_finite() {
            pitch_up.clamp(1.0, 89.9)
        } else {
            89.0
        };
        let max_dn = if pitch_down.is_finite() {
            pitch_down.clamp(1.0, 89.9)
        } else {
            89.0
        };
        let yaw = if self.yaw_deg.is_finite() {
            self.yaw_deg
        } else {
            0.0
        };
        let pitch = if self.pitch_deg.is_finite() {
            self.pitch_deg
        } else {
            0.0
        };
        self.yaw_deg = yaw - right;
        self.pitch_deg = (pitch + down).clamp(-max_up, max_dn);
    }

    /// Puts the yaw on the 16-bit angle grid, truncating toward zero (`client.dll`
    /// `0x1005d780`). Retail does it every frame before the mouse, so slow turns to the right run
    /// a little further than turns to the left.
    pub fn snap_yaw_to_grid(&mut self) {
        let steps = (f64::from(self.yaw_deg) * (65536.0 / 360.0)) as i64 & 0xFFFF;
        self.yaw_deg = (steps as f64 * (360.0 / 65536.0)) as f32;
    }

    pub fn view_matrix(&self) -> Mat4 {
        look_to_rh(self.position, self.forward(), self.view_up())
    }

    /// Rotation-only view matrix for skybox rendering (centered on camera).
    pub fn sky_view_matrix(&self) -> Mat4 {
        look_to_rh(Vec3::ZERO, self.forward(), self.view_up())
    }

    /// Projection matrix honoring `gl_widescreen_yfov`:
    /// - `gl_widescreen_yfov = true` (Build 10210 default): on viewports wider than 3:2 the
    ///   vertical FOV is the 4:3 one for `fov_deg` (~73.74 deg at 90 deg) and the horizontal FOV
    ///   grows (~106.26 deg at 16:9). Narrower viewports are left alone.
    /// - `gl_widescreen_yfov = false` (classic GoldSrc Vert-): keeps horizontal FOV fixed at
    ///   `fov_deg` across all aspect ratios, narrowing vertical FOV on widescreen viewports.
    #[allow(clippy::too_many_arguments)]
    pub fn proj_matrix_ex_yfov(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        fov_deg: f32,
        aspect_mode: &str,
        gl_widescreen_yfov: bool,
        z_near: f32,
        z_far: f32,
    ) -> Mat4 {
        let safe_fov = if fov_deg.is_finite() { fov_deg } else { 90.0 };
        let fov_clamped = safe_fov.clamp(10.0, 150.0);
        let aspect = view_aspect(viewport_w, viewport_h, aspect_mode);
        let vfov = calc_vertical_fov_rad(fov_clamped, aspect, gl_widescreen_yfov);
        perspective_rh_zo(vfov, aspect, z_near.max(0.5), z_far.max(z_near + 1.0))
    }

    /// Hor+ projection matrix anchored to the 4:3 vertical FOV corresponding to `fov_deg`
    /// (`gl_widescreen_yfov = true` Build 10210 default).
    pub fn proj_matrix_ex(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        fov_deg: f32,
        aspect_mode: &str,
        z_near: f32,
        z_far: f32,
    ) -> Mat4 {
        self.proj_matrix_ex_yfov(
            viewport_w,
            viewport_h,
            fov_deg,
            aspect_mode,
            true,
            z_near,
            z_far,
        )
    }

    /// Compute wgpu-compatible right-handed perspective matrix (`z in [0, 1]`) with configurable
    /// `gl_widescreen_yfov` (`true` = Build 10210 Hor+, `false` = classic GoldSrc Vert-).
    pub fn proj_matrix_yfov(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        fov_deg: f32,
        aspect_mode: &str,
        gl_widescreen_yfov: bool,
    ) -> Mat4 {
        self.proj_matrix_ex_yfov(
            viewport_w,
            viewport_h,
            fov_deg,
            aspect_mode,
            gl_widescreen_yfov,
            4.0,
            16384.0,
        )
    }

    /// Compute wgpu-compatible right-handed perspective matrix (`z in [0, 1]`)
    /// using GoldSrc Hor+ FOV (`gl_widescreen_yfov = true`).
    pub fn proj_matrix(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        fov_deg: f32,
        aspect_mode: &str,
    ) -> Mat4 {
        self.proj_matrix_yfov(viewport_w, viewport_h, fov_deg, aspect_mode, true)
    }

    /// The projection of the first-person weapon: the world's, near and far plane included, with
    /// its own `viewmodel_fov`.
    #[allow(clippy::too_many_arguments)]
    pub fn viewmodel_proj_matrix_yfov(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        viewmodel_fov: f32,
        aspect_mode: &str,
        gl_widescreen_yfov: bool,
        z_far: f32,
    ) -> Mat4 {
        self.proj_matrix_ex_yfov(
            viewport_w,
            viewport_h,
            viewmodel_fov,
            aspect_mode,
            gl_widescreen_yfov,
            crate::world_range::Z_NEAR,
            z_far,
        )
    }

    /// [`Self::viewmodel_proj_matrix_yfov`] with `gl_widescreen_yfov` on.
    pub fn viewmodel_proj_matrix_fov(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        viewmodel_fov: f32,
        aspect_mode: &str,
    ) -> Mat4 {
        self.viewmodel_proj_matrix_yfov(
            viewport_w,
            viewport_h,
            viewmodel_fov,
            aspect_mode,
            true,
            crate::world_range::DEFAULT_Z_FAR,
        )
    }

    /// [`Self::viewmodel_proj_matrix_yfov`] at 90 degrees with `gl_widescreen_yfov` on.
    pub fn viewmodel_proj_matrix(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        aspect_mode: &str,
    ) -> Mat4 {
        self.viewmodel_proj_matrix_fov(viewport_w, viewport_h, 90.0, aspect_mode)
    }
}

/// Width over height of the picture for `vid_aspect_mode`.
pub fn view_aspect(viewport_w: f32, viewport_h: f32, aspect_mode: &str) -> f32 {
    if aspect_mode.eq_ignore_ascii_case("4:3_stretch") {
        4.0 / 3.0
    } else if aspect_mode.eq_ignore_ascii_case("16:10") {
        16.0 / 10.0
    } else if viewport_w.is_finite() && viewport_h.is_finite() {
        (viewport_w.max(1.0) / viewport_h.max(1.0)).max(0.1)
    } else {
        4.0 / 3.0
    }
}

/// Vertical FOV in radians for a horizontal `fov_deg` and a viewport `aspect` (`hw.dll`
/// `0x10244d90`): `tan(hfov / 2) / aspect`, except that `gl_widescreen_yfov` first widens the
/// horizontal FOV by `aspect * 3/4` when `aspect > 1.5`, which keeps the 4:3 vertical FOV.
pub fn calc_vertical_fov_rad(fov_deg: f32, aspect: f32, gl_widescreen_yfov: bool) -> f32 {
    let half_tan = (fov_deg.clamp(10.0, 150.0).to_radians() * 0.5).tan();
    let denom = if gl_widescreen_yfov && aspect > 1.5 {
        4.0 / 3.0
    } else {
        aspect.max(0.1)
    };
    2.0 * (half_tan / denom).atan()
}

/// The four side planes of a picture (`R_SetFrustum`, `hw.dll` `0x10244d90`). There is no near or
/// far plane.
#[derive(Debug, Clone, Copy)]
pub struct SidePlanes {
    pub eye: Vec3,
    forward: Vec3,
    normals: [Vec3; 4],
}

impl SidePlanes {
    pub fn new(
        eye: Vec3,
        angles: Vec3,
        fov_deg: f32,
        aspect: f32,
        gl_widescreen_yfov: bool,
    ) -> Self {
        let (forward, right, up) = crate::render::scene::angle_vectors(angles);
        let v = calc_vertical_fov_rad(fov_deg, aspect, gl_widescreen_yfov) * 0.5;
        let h = (v.tan() * aspect.max(0.1)).atan();
        let normals = [(h, right), (h, -right), (v, up), (v, -up)]
            .map(|(angle, side)| forward * angle.sin() + side * angle.cos());
        Self {
            eye,
            forward,
            normals,
        }
    }

    /// `R_CullBox` (`hw.dll` `0x102424d0`): false when the box lies behind one of the planes.
    pub fn show_box(&self, mins: Vec3, maxs: Vec3) -> bool {
        let (center, half) = ((mins + maxs) * 0.5 - self.eye, (maxs - mins) * 0.5);
        self.normals
            .iter()
            .all(|n| center.dot(*n) + half.dot(n.abs()) >= 0.0)
    }

    /// The same for a ball (`particleman.dll` `0x10001bc0`).
    pub fn show_ball(&self, center: Vec3, radius: f32) -> bool {
        self.normals
            .iter()
            .all(|n| (center - self.eye).dot(*n) > -radius)
    }

    /// The cull of studio models on a server for one player (`hw.dll` `0x101f1ab0`): false only
    /// when the whole box is behind the eye.
    pub fn box_ahead(&self, mins: Vec3, maxs: Vec3) -> bool {
        let (center, half) = ((mins + maxs) * 0.5 - self.eye, (maxs - mins) * 0.5);
        center.dot(self.forward) + half.dot(self.forward.abs()) >= 0.0
    }
}

/// Right-handed look-to view matrix mapping `dir` to `-Z` and `up` to `+Y` in view space.
fn look_to_rh(eye: Vec3, dir: Vec3, up: Vec3) -> Mat4 {
    let f = dir.normalize();
    let s = f.cross(up).normalize();
    let u = s.cross(f);
    Mat4::from_cols(
        glam::Vec4::new(s.x, u.x, -f.x, 0.0),
        glam::Vec4::new(s.y, u.y, -f.y, 0.0),
        glam::Vec4::new(s.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// Right-handed perspective projection mapping depth to `[0, 1]` for `wgpu`.
fn perspective_rh_zo(fov_y_radians: f32, aspect_ratio: f32, z_near: f32, z_far: f32) -> Mat4 {
    let f = 1.0 / (0.5 * fov_y_radians).tan();
    let r = z_far / (z_near - z_far);
    Mat4::from_cols(
        glam::Vec4::new(f / aspect_ratio, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, f, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, r, -1.0),
        glam::Vec4::new(0.0, 0.0, r * z_near, 0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_projects_point_in_front_into_wgpu_ndc() {
        let cam = Camera::default();
        let vp = cam.proj_matrix(1280.0, 800.0, 90.0, "widescreen") * cam.view_matrix();
        let target = cam.position + cam.forward() * 100.0;
        let clip = vp * target.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() < 1e-4);
        assert!(ndc.y.abs() < 1e-4);
        assert!(ndc.z > 0.0 && ndc.z < 1.0);
    }

    /// `sensitivity 3`, `m_yaw 0.022`, `frames` frames of `counts` each: the total turn right.
    fn turn_right(cam: &mut Camera, counts: f32, frames: u32) {
        for _ in 0..frames {
            cam.snap_yaw_to_grid();
            cam.turn(counts * 3.0 * 0.022, 0.0, 89.0, 89.0);
        }
    }

    #[test]
    fn slow_turns_run_further_right_than_left_as_in_retail() {
        for (counts, right, left) in [
            (1.0, 0.07136, 0.06592),
            (2.0, 0.13728, 0.13184),
            (5.0, 0.33503, 0.32959),
            (20.0, 1.32381, 1.31838),
        ] {
            let mut cam = Camera {
                yaw_deg: 180.0,
                ..Camera::default()
            };
            turn_right(&mut cam, counts, 100);
            let got = (180.0 - cam.yaw_deg) / 100.0;
            assert!((got - right).abs() < 1e-5, "{counts} right: {got}");
            cam.yaw_deg = 180.0;
            turn_right(&mut cam, -counts, 100);
            let got = (cam.yaw_deg - 180.0) / 100.0;
            assert!((got - left).abs() < 1e-5, "{counts} left: {got}");
        }
        // 200 counts right and 200 back end 200 grid steps to the right.
        let mut cam = Camera {
            yaw_deg: 180.0,
            ..Camera::default()
        };
        turn_right(&mut cam, 1.0, 200);
        turn_right(&mut cam, -1.0, 200);
        cam.snap_yaw_to_grid();
        assert!(
            (cam.yaw_deg - 180.0 + 1.0986).abs() < 0.006,
            "{}",
            cam.yaw_deg
        );
    }

    #[test]
    fn the_yaw_grid_is_stable_and_truncates_toward_zero() {
        let snapped = |yaw_deg: f32| {
            let mut cam = Camera {
                yaw_deg,
                ..Camera::default()
            };
            cam.snap_yaw_to_grid();
            cam.yaw_deg
        };
        let step = 360.0 / 65536.0;
        for i in 0..65536 {
            let yaw = (f64::from(i) * step) as f32;
            assert_eq!(snapped(yaw), yaw, "step {i}");
        }
        // Below zero the truncation goes up, then the value wraps.
        assert_eq!(snapped((-1.5 * step) as f32), (65535.0 * step) as f32);
        assert_eq!(snapped((1.5 * step) as f32), step as f32);
        assert_eq!(snapped(360.0), 0.0);
        assert_eq!(snapped(f32::NAN), 0.0);
    }

    #[test]
    fn roll_sign_and_non_finite_guards_hold() {
        let mut cam = Camera {
            roll_deg: 90.0,
            ..Camera::default()
        };
        let up = cam.view_up();
        assert!((up - Vec3::new(0.0, -1.0, 0.0)).length() < 1e-5, "{up:?}");

        cam.apply_mouse_delta(f32::NAN, 10.0, 3.0, 0.022, 0.022);
        assert!(cam.yaw_deg.is_finite() && cam.pitch_deg.is_finite());

        cam.roll_deg = f32::NAN;
        assert_eq!(cam.view_up(), Vec3::Z);
        let vm = cam.view_matrix();
        let pm = cam.proj_matrix(f32::NAN, 800.0, f32::NAN, "widescreen");
        assert!(vm.is_finite() && pm.is_finite());
    }

    #[test]
    fn gl_widescreen_yfov_switches_between_hor_plus_and_vert_minus() {
        let cam = Camera::default();
        let p_43_hor = cam.proj_matrix_yfov(800.0, 600.0, 90.0, "widescreen", true);
        let p_43_vert = cam.proj_matrix_yfov(800.0, 600.0, 90.0, "widescreen", false);
        // At 4:3, Hor+ and Vert- produce identical projection matrices (~73.74 deg vfov, 90 deg hfov).
        assert!((p_43_hor.x_axis.x - p_43_vert.x_axis.x).abs() < 1e-5);
        assert!((p_43_hor.y_axis.y - p_43_vert.y_axis.y).abs() < 1e-5);

        let p_169_hor = cam.proj_matrix_yfov(1920.0, 1080.0, 90.0, "widescreen", true);
        let p_169_vert = cam.proj_matrix_yfov(1920.0, 1080.0, 90.0, "widescreen", false);

        // Hor+ (`gl_widescreen_yfov 1`): vertical focal length (`y_axis.y`) stays identical to 4:3,
        // while horizontal focal length (`x_axis.x`) shrinks (~106.26 deg hfov).
        assert!(
            (p_169_hor.y_axis.y - p_43_hor.y_axis.y).abs() < 1e-5,
            "Hor+ must preserve 4:3 vertical FOV"
        );
        let hfov_hor = 2.0 * (1.0 / p_169_hor.x_axis.x).atan().to_degrees();
        assert!(
            (hfov_hor - 106.2602).abs() < 0.05,
            "expected ~106.26 deg Hor+ hfov at 16:9, got {hfov_hor}"
        );

        // Vert- (`gl_widescreen_yfov 0`): horizontal focal length (`x_axis.x`) stays locked to 90 deg,
        // while vertical FOV narrows to ~58.72 deg at 16:9.
        let hfov_vert = 2.0 * (1.0 / p_169_vert.x_axis.x).atan().to_degrees();
        let vfov_vert = 2.0 * (1.0 / p_169_vert.y_axis.y).atan().to_degrees();
        assert!(
            (hfov_vert - 90.0).abs() < 0.05,
            "expected 90 deg Vert- hfov at 16:9, got {hfov_vert}"
        );
        assert!(
            (vfov_vert - 58.7155).abs() < 0.05,
            "expected ~58.72 deg Vert- vfov at 16:9, got {vfov_vert}"
        );
        assert!(
            p_169_vert.y_axis.y > p_169_hor.y_axis.y,
            "Vert- must crop vertical FOV relative to Hor+ on 16:9"
        );

        // Viewmodel projection honors gl_widescreen_yfov identically.
        let vm_hor =
            cam.viewmodel_proj_matrix_yfov(1920.0, 1080.0, 90.0, "widescreen", true, 4096.0);
        let vm_vert =
            cam.viewmodel_proj_matrix_yfov(1920.0, 1080.0, 90.0, "widescreen", false, 4096.0);
        assert!((vm_hor.x_axis.x - p_169_hor.x_axis.x).abs() < 1e-5);
        assert!((vm_vert.x_axis.x - p_169_vert.x_axis.x).abs() < 1e-5);
    }

    #[test]
    fn widescreen_fov_starts_above_three_to_two_as_in_retail() {
        // (aspect, corrected): 5:4, 4:3 and 3:2 stay at the plain horizontal FOV.
        for (w, h, widened) in [
            (1280.0f32, 1024.0f32, false),
            (1024.0, 768.0, false),
            (1440.0, 960.0, false),
            (1280.0, 800.0, true),
            (1366.0, 768.0, true),
            (1920.0, 1080.0, true),
            (2560.0, 1080.0, true),
        ] {
            for fov in [90.0f32, 55.0, 40.0, 15.0, 10.0, 150.0] {
                let p = Camera::default().proj_matrix_yfov(w, h, fov, "widescreen", true);
                let half = (fov.to_radians() * 0.5).tan();
                let across = if widened { half * (w / h) * 0.75 } else { half };
                let rel = |a: f32, b: f32| (a / b - 1.0).abs();
                assert!(rel(1.0 / p.x_axis.x, across) < 1e-4, "{w}x{h} fov {fov}");
                assert!(rel(1.0 / p.y_axis.y, across * h / w) < 1e-4, "{w}x{h}");
            }
        }
    }

    #[test]
    fn alone_on_the_server_only_boxes_behind_the_eye_are_culled() {
        let eye = Vec3::new(5.0, 6.0, 7.0);
        let at = |angles: Vec3, x: f32, y: f32| {
            let (c, h) = (eye + Vec3::new(x, y, 0.0), Vec3::splat(16.0));
            SidePlanes::new(eye, angles, 90.0, 4.0 / 3.0, true).box_ahead(c - h, c + h)
        };
        // Far to the side, outside the four side planes.
        assert!(at(Vec3::ZERO, 1.0, 5000.0));
        assert!(at(Vec3::ZERO, -15.9, 5000.0));
        assert!(!at(Vec3::ZERO, -16.1, 0.0));
        assert!(at(Vec3::new(0.0, 180.0, 0.0), -16.1, 0.0));
    }

    #[test]
    fn a_box_is_culled_by_the_four_side_planes_only() {
        let at = |angles: Vec3, x: f32, y: f32, z: f32, half: f32| {
            let c = Vec3::new(x, y, z);
            let h = Vec3::splat(half);
            SidePlanes::new(Vec3::ZERO, angles, 90.0, 16.0 / 9.0, true).show_box(c - h, c + h)
        };
        let ahead = Vec3::ZERO;
        // 16:9 with the 4:3 vertical FOV: the slopes of the planes are 4/3 and 3/4.
        assert!(at(ahead, 100.0, 133.0, 0.0, 0.0));
        assert!(!at(ahead, 100.0, 134.0, 0.0, 0.0));
        assert!(at(ahead, 100.0, 0.0, -74.9, 0.0));
        assert!(!at(ahead, 100.0, 0.0, -75.1, 0.0));
        // A box counts as soon as one corner is inside: 0.75 * (x + 16) against 53 - 16.
        assert!(at(ahead, 33.4, 0.0, -53.0, 16.0));
        assert!(!at(ahead, 33.2, 0.0, -53.0, 16.0));
        // No far plane, nothing behind, and the planes turn with the view.
        assert!(at(ahead, 1.0e5, 0.0, 0.0, 0.0));
        assert!(!at(ahead, -100.0, 0.0, 0.0, 16.0));
        assert!(at(Vec3::new(0.0, 90.0, 0.0), 0.0, 100.0, 0.0, 0.0));
        assert!(at(Vec3::new(60.0, 0.0, 0.0), 30.0, 0.0, -53.0, 0.0));
    }

    #[test]
    fn a_punch_past_straight_up_tips_the_view_over_like_angle_vectors() {
        let cam = |pitch_deg: f32, roll_deg: f32| Camera {
            pitch_deg,
            yaw_deg: 30.0,
            roll_deg,
            position: Vec3::ZERO,
        };
        for (pitch, roll) in [(-95.0, 0.0), (92.0, 3.0), (-89.0, 80.0), (20.0, -7.0)] {
            let c = cam(pitch, roll);
            let (f, r, u) = crate::render::scene::angle_vectors(Vec3::new(pitch, c.yaw_deg, roll));
            let m = c.view_matrix();
            assert!((m.transform_vector3(f) - Vec3::NEG_Z).length() < 1e-4);
            assert!((m.transform_vector3(r) - Vec3::X).length() < 1e-4);
            assert!((m.transform_vector3(u) - Vec3::Y).length() < 1e-4);
        }
    }
}
