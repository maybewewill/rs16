//! Authentic GoldSrc first-person view & HUD effects:
//! - The first-person camera and gun (`RefdefState`, retail `V_CalcNormalRefdef`): bob, water,
//!   strafe roll, idle, punch, stair and mover smoothing
//! - View bob (`cl_bob`, `cl_bobcycle`, `cl_bobup` -> `V_CalcBob`)
//! - Strafe view roll (`cl_rollangle`, `cl_rollspeed` -> `V_CalcRoll`)
//! - Weapon viewmodel lag/sway (`cl_viewmodel_lag` -> `V_CalcViewModelLag`)
//! - `ScreenShake` engine shake (view-origin offset + roll, `pfnApplyShake`)
//! - `ScreenFade` (`FFADE_IN`, `FFADE_OUT`, `FFADE_MODULATE`, `FFADE_STAYOUT`, `FFADE_LONGFADE`)

use cs_clientcore::hud::{
    FFADE_LONGFADE, FFADE_MODULATE, FFADE_OUT, FFADE_STAYOUT, ScreenFade, ScreenShake,
};
use cs_pm::collision::CONTENTS_WATER;
use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BobParams {
    pub cl_bob: f32,
    pub cl_bobcycle: f32,
    pub cl_bobup: f32,
}

impl Default for BobParams {
    fn default() -> Self {
        Self {
            cl_bob: 0.01,
            cl_bobcycle: 0.8,
            cl_bobup: 0.5,
        }
    }
}

/// The bob for a position in the cycle: `cycle` is 0..1, `speed` the horizontal speed.
fn bob_at(cycle: f32, speed: f32, params: &BobParams) -> f32 {
    use std::f64::consts::PI;
    let up = params.cl_bobup;
    let phase = if cycle < up {
        f64::from(cycle) * PI / f64::from(up)
    } else {
        PI + f64::from(cycle - up) * PI / (1.0 - f64::from(up))
    };
    let amount = f64::from(speed * params.cl_bob);
    let bob = (phase.sin() * (amount * 0.7) + amount * 0.3) as f32;
    if bob.is_finite() {
        bob.clamp(-7.0, 4.0)
    } else {
        0.0
    }
}

/// The retail `V_CalcBob` value `bobtime` seconds into the cycle clock.
pub fn calc_bob(bobtime: f64, velocity: Vec3, params: &BobParams) -> f32 {
    let cycle_time = params.cl_bobcycle.max(0.1);
    let turns = (bobtime / f64::from(cycle_time)) as i32 as f32;
    let cycle = (bobtime - f64::from(turns * cycle_time)) as f32 / cycle_time;
    bob_at(cycle, velocity.truncate().length(), params)
}

/// The bob clock of `V_CalcBob` (`client.dll` `0x1006ab20`). It runs on every frame whose client
/// time moved, on the ground, in the air and on ladders alike: the original only stops it for
/// `onground == -1`, and the engine hands the client a plain 0/1 there.
#[derive(Debug, Clone, Default)]
pub struct BobState {
    bobtime: f64,
    last_time: Option<f32>,
    last_bob: f32,
}

impl BobState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Accumulated bob clock in seconds.
    pub fn bobtime(&self) -> f64 {
        self.bobtime
    }

    pub fn calc(&mut self, frametime: f32, time: f32, velocity: Vec3, params: &BobParams) -> f32 {
        if self.last_time == Some(time) || !frametime.is_finite() || !velocity.is_finite() {
            return self.last_bob;
        }
        self.last_time = Some(time);
        self.bobtime += f64::from(frametime);
        self.last_bob = calc_bob(self.bobtime, velocity, params);
        self.last_bob
    }
}

/// GoldSrc `V_AddIdle` (`client.dll` `0x101065b4..1010662c`) angular drift offsets in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewIdleAngles {
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
}

/// Compute `V_AddIdle` offsets (`v_iyaw_cycle=2.0, v_iyaw_level=0.3`,
/// `v_iroll_cycle=0.5, v_iroll_level=0.1`, `v_ipitch_cycle=1.0, v_ipitch_level=0.3`).
pub fn calc_view_idle(time_sec: f32, idle_scale: f32) -> ViewIdleAngles {
    if !idle_scale.is_finite() || idle_scale == 0.0 {
        return ViewIdleAngles::default();
    }
    ViewIdleAngles {
        pitch: idle_scale * (time_sec * 1.0).sin() * 0.3,
        yaw: idle_scale * (time_sec * 2.0).sin() * 0.3,
        roll: idle_scale * (time_sec * 0.5).sin() * 0.1,
    }
}

/// The gun's `(yaw_deg, pitch_deg, roll_deg)` as drawn, for a camera that holds the idle sway but
/// neither punch, strafe roll nor shake (`client.dll` `0x1006b52f..1006b7a0`). The original stores
/// the pitch negated and the model transform negates it back, so the bob and the idle sway both
/// tip the drawn gun further down.
pub fn calc_viewmodel_angles(
    view_yaw: f32,
    view_pitch: f32,
    view_roll: f32,
    bob: f32,
    idle: ViewIdleAngles,
) -> (f32, f32, f32) {
    let vm_yaw = view_yaw - (idle.yaw + bob * 0.5);
    let vm_pitch = view_pitch + bob * 0.3 + idle.pitch * 0.5;
    let vm_roll = view_roll - (idle.roll + bob);
    (vm_yaw, vm_pitch, vm_roll)
}

/// `V_CalcRoll`: strafe roll angle in degrees from the sideways speed.
pub fn calc_roll(yaw_deg: f32, velocity: Vec3, rollangle: f32, rollspeed: f32) -> f32 {
    let right = cs_pm::pm::math::angle_vectors(Vec3::new(0.0, yaw_deg, 0.0)).1;
    roll_from_side_speed(velocity.dot(right), rollangle, rollspeed)
}

fn roll_from_side_speed(side: f32, rollangle: f32, rollspeed: f32) -> f32 {
    let sign = if side >= 0.0 { 1.0 } else { -1.0 };
    let side = side.abs();
    let value = if rollspeed > side {
        rollangle * side / rollspeed
    } else {
        rollangle
    };
    value * sign
}

/// Stateful weapon viewmodel inertia / lag (`V_CalcViewModelLag`, `cl_viewmodel_lag`).
#[derive(Debug, Clone, Default)]
pub struct ViewModelLagState {
    last_forward: Option<Vec3>,
    lag_offset: Vec3,
}

impl ViewModelLagState {
    pub fn reset(&mut self) {
        self.last_forward = None;
        self.lag_offset = Vec3::ZERO;
    }

    pub fn update(&mut self, forward: Vec3, dt: f32, lag_scale: f32) -> Vec3 {
        let dir = forward.normalize_or(Vec3::X);
        if lag_scale <= 0.001 || dt <= 0.0 {
            self.last_forward = Some(dir);
            self.lag_offset = Vec3::ZERO;
            return Vec3::ZERO;
        }
        let prev = self.last_forward.unwrap_or(dir);
        let delta = dir - prev;
        self.last_forward = Some(dir);
        let damping = (dt * 12.0).clamp(0.0, 1.0);
        self.lag_offset = self.lag_offset.lerp(-delta * 6.0 * lag_scale, damping);
        if self.lag_offset.length() > 1.5 {
            self.lag_offset = self.lag_offset.normalize() * 1.5;
        }
        self.lag_offset
    }
}

/// The view-origin offset and roll `pfnApplyShake( vieworg, viewangles, 1.0 )` adds
/// (`(origin_offset, roll_deg)`), from the engine shake state [`ScreenShake`] already updated
/// for this frame.
pub fn calc_screen_shake(shake: &ScreenShake) -> (Vec3, f32) {
    (Vec3::from(shake.applied_offset), shake.applied_roll)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedScreenFade {
    pub rgba: [f32; 4],
    pub modulate: bool,
}

/// Evaluate the engine's `ScreenFade` (hw.dll `0x10232160` message, `0x102316a0` alpha,
/// `0x10243ea0` draw). `FFADE_LONGFADE` (8) makes `duration` / `hold_time` 8.8 instead of 4.12
/// fixed point. For `FFADE_MODULATE` the returned `rgba` is the per-channel multiplier of the
/// destination (`(alpha * (c - 255) + 65025) >> 8`, alpha 1.0); otherwise colour and alpha.
pub fn evaluate_screen_fade(fade: Option<&ScreenFade>, now: f64) -> Option<EvaluatedScreenFade> {
    let f = fade?;
    let stayout = f.flags & FFADE_STAYOUT != 0;
    let fade_out = f.flags & FFADE_OUT != 0;
    let modulate = f.flags & FFADE_MODULATE != 0;
    let scale = if f.flags & FFADE_LONGFADE != 0 {
        256.0
    } else {
        4096.0
    };
    let dur = f64::from(f.duration) / scale;
    let hold = f64::from(f.hold_time) / scale;
    let alpha = f64::from(f.color[3]);
    let start = f.started_at;
    // Message handler: a zero duration leaves the speed at 0 and the times unset.
    let (speed, fade_end, fade_reset, total_end) = if f.duration == 0 {
        (0.0, dur, 0.0, hold)
    } else if !fade_out {
        let total = hold + start;
        (alpha / dur, total + dur, 0.0, total)
    } else {
        let end = dur + start;
        (-alpha / dur, end, end, end + hold)
    };
    // `sub_102316A0`.
    if now > total_end && now > fade_end && !stayout {
        return None;
    }
    let level = if !stayout {
        let mut v = (fade_end - now) * speed;
        if fade_out {
            v += alpha;
        }
        v
    } else if !fade_out || fade_reset <= now {
        alpha
    } else {
        (fade_reset - now) * speed + alpha
    };
    let a = if (level as i32) <= i32::from(f.color[3]) {
        (level as i32).max(0)
    } else {
        i32::from(f.color[3])
    };
    if a <= 0 {
        return None;
    }
    if modulate {
        let mul = |c: u8| ((a * (i32::from(c) - 255) + 65025) >> 8).clamp(0, 255) as f32 / 255.0;
        Some(EvaluatedScreenFade {
            rgba: [mul(f.color[0]), mul(f.color[1]), mul(f.color[2]), 1.0],
            modulate,
        })
    } else {
        Some(EvaluatedScreenFade {
            rgba: [
                f32::from(f.color[0]) / 255.0,
                f32::from(f.color[1]) / 255.0,
                f32::from(f.color[2]) / 255.0,
                a as f32 / 255.0,
            ],
            modulate,
        })
    }
}

/// Stair smoothing of `client.dll` `0x1006ab20`: while on the ground and not carried by a mover, a
/// rise of `simorg.z` is followed at 150 units per second, never more than 18 units behind. There
/// is no reset for large rises or teleports: they start 18 units low and catch up.
#[derive(Debug, Clone, Default)]
pub struct StairSmoothState {
    old_z: f32,
    last_time: f32,
}

impl StairSmoothState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The Z offset (`<= 0.0`) of the eye and the gun at client time `time`.
    pub fn offset(&mut self, foot_z: f32, on_ground: bool, smoothing: bool, time: f32) -> f32 {
        let elapsed = (time - self.last_time).max(0.0);
        self.last_time = time;
        if smoothing || !on_ground || foot_z - self.old_z <= 0.0 {
            self.old_z = foot_z;
            return 0.0;
        }
        self.old_z = (self.old_z + elapsed * 150.0).min(foot_z);
        if foot_z - self.old_z > 18.0 {
            self.old_z = foot_z - 18.0;
        }
        self.old_z - foot_z
    }
}

const ORIGIN_RING: usize = 64;

/// The origin history of `cl_vsmoothing`: a player carried by a mover in a multiplayer game is
/// drawn where they were `cl_vsmoothing` seconds ago.
#[derive(Debug, Clone)]
pub struct MoverSmoothState {
    origins: [Vec3; ORIGIN_RING],
    times: [f32; ORIGIN_RING],
    current: usize,
    last_origin: Vec3,
}

impl Default for MoverSmoothState {
    fn default() -> Self {
        Self {
            origins: [Vec3::ZERO; ORIGIN_RING],
            times: [0.0; ORIGIN_RING],
            current: 0,
            last_origin: Vec3::ZERO,
        }
    }
}

impl MoverSmoothState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Records `origin` and gives the offset to add to it, the eye and the gun. `delay` is
    /// `cl_vsmoothing` while smoothing applies and `None` otherwise.
    pub fn offset(&mut self, origin: Vec3, time: f32, delay: Option<f32>) -> Vec3 {
        if (origin - self.last_origin).length() != 0.0 {
            let slot = self.current % ORIGIN_RING;
            self.origins[slot] = origin;
            self.times[slot] = time;
            self.current += 1;
            self.last_origin = origin;
        }
        let Some(delay) = delay.filter(|d| *d != 0.0) else {
            return Vec3::ZERO;
        };
        let target = time - delay.max(0.0);
        // Slots count down from the one before the newest entry; the ring index wraps below zero.
        let newest = self.current + ORIGIN_RING - 1;
        let Some(found) = (1..ORIGIN_RING - 1)
            .map(|i| (newest - i) % ORIGIN_RING)
            .find(|&slot| target >= self.times[slot])
        else {
            return Vec3::ZERO;
        };
        let next = (found + 1) % ORIGIN_RING;
        let span = self.times[next] - self.times[found];
        if self.times[found] == 0.0 || span <= 0.0 {
            return Vec3::ZERO;
        }
        let delta = self.origins[next] - self.origins[found];
        if delta.length() >= 64.0 {
            return Vec3::ZERO;
        }
        let fraction = ((target - self.times[found]) / span).min(1.0);
        self.origins[found] + delta * fraction - origin
    }
}

/// How far the eye is moved off the water surface (`waterlevel >= 2`): down to `distance` below
/// the eye while that is still water, or up to `distance` above it when the head is submerged, so
/// the view never cuts the surface. `contents` is the engine's point contents.
pub fn calc_water_offset(
    eye: Vec3,
    waterlevel: i32,
    distance: i32,
    contents: &dyn Fn(Vec3) -> i32,
) -> f32 {
    if waterlevel < 2 {
        return 0.0;
    }
    let dist = distance as f32;
    let mut point = eye;
    let submerged = waterlevel != 2;
    let step = if submerged { -1.0 } else { 1.0 };
    point.z -= step * dist;
    for _ in 0..distance {
        let in_liquid = contents(point) <= CONTENTS_WATER;
        if in_liquid == submerged {
            break;
        }
        point.z += step;
    }
    point.z + step * dist - eye.z
}

/// The cvars the view set-up reads each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefdefCvars {
    /// `scr_ofsx`, `scr_ofsy`, `scr_ofsz`: forward, right and up of the view angles.
    pub view_ofs: Vec3,
    pub bob: BobParams,
    pub cl_waterdist: f32,
    pub cl_vsmoothing: f32,
    /// The original has no cvar for it: 0 in play, 1 in the intermission.
    pub idle_scale: f32,
}

impl Default for RefdefCvars {
    fn default() -> Self {
        Self {
            bob: BobParams::default(),
            cl_waterdist: 4.0,
            cl_vsmoothing: 0.05,
            idle_scale: 0.0,
            view_ofs: Vec3::ZERO,
        }
    }
}

/// What `V_CalcNormalRefdef` reads of `ref_params_t` and the engine for one frame.
#[derive(Clone, Copy)]
pub struct RefdefInput<'a> {
    pub frametime: f32,
    /// `cl.time`.
    pub time: f32,
    pub simorg: Vec3,
    pub viewheight: Vec3,
    pub simvel: Vec3,
    /// `cl.viewangles` (pitch, yaw, roll).
    pub cl_viewangles: Vec3,
    pub crosshairangle: Vec3,
    pub punchangle: Vec3,
    pub onground: bool,
    pub waterlevel: i32,
    /// The Z scale of the water the player is in (its wave height).
    pub water_wave: f32,
    /// `health <= 0`.
    pub dead: bool,
    /// The player is carried by a mover (`clientdata.pushmsec`).
    pub smoothing: bool,
    pub multiplayer: bool,
    /// `movevars.rollangle` / `rollspeed`, set by the server.
    pub rollangle: f32,
    pub rollspeed: f32,
    /// The engine's screen shake for this frame.
    pub shake_origin: Vec3,
    pub shake_roll: f32,
    /// `PM_PointContents`.
    pub contents: &'a dyn Fn(Vec3) -> i32,
}

/// The finished first-person view.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RefdefView {
    pub eye: Vec3,
    /// The camera angles: idle, strafe roll, shake and punch included, not limited in any way.
    pub angles: Vec3,
    pub gun_origin: Vec3,
    /// The gun's angles as drawn (positive pitch looks down, like the camera's).
    pub gun_angles: Vec3,
    pub bob: f32,
}

/// The part of `V_CalcNormalRefdef` that lives from frame to frame.
#[derive(Debug, Clone, Default)]
pub struct RefdefState {
    pub bob: BobState,
    pub stairs: StairSmoothState,
    pub mover: MoverSmoothState,
}

impl RefdefState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The camera and the gun of one frame, in the original's order: bob, shake, the 1/32 nudge,
    /// water, strafe roll, idle, the gun from the view angles without punch, then punch on the
    /// camera only, then stair and mover smoothing on both.
    pub fn calc(&mut self, input: &RefdefInput<'_>, cvars: &RefdefCvars) -> RefdefView {
        let bob = self
            .bob
            .calc(input.frametime, input.time, input.simvel, &cvars.bob);
        let up = |z: f32| Vec3::new(0.0, 0.0, z);
        let base = input.simorg + input.viewheight;

        let mut eye = base + up(bob) + input.shake_origin + Vec3::splat(0.03125);
        let water = if input.waterlevel >= 2 {
            let distance = cvars.cl_waterdist as i32;
            let distance = (input.water_wave * 16.0 + distance as f32) as i32;
            calc_water_offset(
                eye,
                input.waterlevel,
                distance.clamp(0, 4096),
                input.contents,
            )
        } else {
            0.0
        };
        eye.z += water;

        let idle = calc_view_idle(input.time, cvars.idle_scale);
        let (forward, right, above) = crate::render::scene::angle_vectors(input.cl_viewangles);
        // In a game of one player only (client.dll `0x1006d610`); the gun does not move with it.
        if !input.multiplayer {
            let ofs = cvars.view_ofs;
            eye += forward * ofs.x + right * ofs.y + above * ofs.z;
        }
        let mut angles = input.cl_viewangles;
        angles.z += input.shake_roll;
        angles.z += roll_from_side_speed(input.simvel.dot(right), input.rollangle, input.rollspeed);
        if input.dead && input.viewheight.z != 0.0 {
            angles.z = 80.0;
        }
        angles += Vec3::new(idle.pitch, idle.yaw, idle.roll);

        let (gun_yaw, gun_pitch, gun_roll) = calc_viewmodel_angles(
            angles.y + input.crosshairangle.y,
            angles.x - input.crosshairangle.x * 0.25,
            input.cl_viewangles.z + input.shake_roll * 0.9,
            bob,
            idle,
        );
        let mut gun_origin =
            base + up(water) + input.shake_origin * 0.9 + forward * (bob * 0.4) + up(bob - 1.0);

        angles += input.punchangle;

        let stairs =
            up(self
                .stairs
                .offset(input.simorg.z, input.onground, input.smoothing, input.time));
        let delay = (input.smoothing && input.multiplayer).then_some(cvars.cl_vsmoothing);
        let mover = self.mover.offset(input.simorg, input.time, delay);
        eye += stairs + mover;
        gun_origin += stairs + mover;

        RefdefView {
            eye,
            angles,
            gun_origin,
            gun_angles: Vec3::new(gun_pitch, gun_yaw, gun_roll),
            bob,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scr_ofs_moves_the_eye_of_a_single_player_only() {
        let cvars = RefdefCvars {
            view_ofs: Vec3::new(10.0, 20.0, 30.0),
            ..RefdefCvars::default()
        };
        let none = |_: Vec3| 0;
        let mut input = RefdefInput {
            frametime: 0.01,
            time: 0.0,
            simorg: Vec3::ZERO,
            viewheight: Vec3::ZERO,
            simvel: Vec3::ZERO,
            cl_viewangles: Vec3::ZERO,
            crosshairangle: Vec3::ZERO,
            punchangle: Vec3::ZERO,
            onground: false,
            waterlevel: 0,
            water_wave: 0.0,
            dead: false,
            smoothing: false,
            multiplayer: true,
            rollangle: 0.0,
            rollspeed: 0.0,
            shake_origin: Vec3::ZERO,
            shake_roll: 0.0,
            contents: &none,
        };
        let many = RefdefState::default().calc(&input, &cvars);
        input.multiplayer = false;
        let one = RefdefState::default().calc(&input, &cvars);
        // Yaw 0: forward is +x, right is -y.
        assert!((one.eye - many.eye - Vec3::new(10.0, -20.0, 30.0)).length() < 1e-4);
        assert_eq!(one.gun_origin, many.gun_origin);
    }

    /// One frame of `tests/data/refdef_series.txt`: inputs we made up and what the original
    /// function gave for them when it was run in an emulator.
    struct Frame {
        input: Vec<f32>,
        want: Vec<f32>,
    }

    fn reference_series() -> Vec<(String, RefdefCvars, Vec<Frame>)> {
        let mut out: Vec<(String, RefdefCvars, Vec<Frame>)> = Vec::new();
        for line in include_str!("../tests/data/refdef_series.txt").lines() {
            let mut words = line.split_whitespace();
            let kind = words.next().unwrap_or("#");
            if kind == "#" {
                continue;
            }
            let name = (kind == "S").then(|| words.next().expect("name").to_string());
            let v: Vec<f32> = words.map(|w| w.parse().expect("number")).collect();
            match kind {
                "S" => out.push((
                    name.expect("name"),
                    RefdefCvars {
                        bob: BobParams {
                            cl_bob: v[0],
                            cl_bobcycle: v[1],
                            cl_bobup: v[2],
                        },
                        cl_waterdist: v[3],
                        cl_vsmoothing: v[4],
                        idle_scale: 0.0,
                        view_ofs: Vec3::ZERO,
                    },
                    Vec::new(),
                )),
                "I" => out.last_mut().expect("series").2.push(Frame {
                    input: v,
                    want: Vec::new(),
                }),
                "O" => {
                    out.last_mut()
                        .expect("series")
                        .2
                        .last_mut()
                        .expect("I")
                        .want = v
                }
                other => panic!("unknown line {other}"),
            }
        }
        out
    }

    #[test]
    fn the_view_set_up_matches_the_original_function_frame_by_frame() {
        let series = reference_series();
        assert_eq!(series.len(), 7);
        let mut frames = 0;
        for (name, mut cvars, list) in series {
            let mut state = RefdefState::default();
            for (n, f) in list.iter().enumerate() {
                let i = &f.input;
                let v3 = |at: usize| Vec3::new(i[at], i[at + 1], i[at + 2]);
                let surface = i[10];
                cvars.idle_scale = i[9];
                let got = state.calc(
                    &RefdefInput {
                        frametime: i[0],
                        time: i[1],
                        onground: i[2] != 0.0,
                        waterlevel: i[3] as i32,
                        dead: i[4] != 0.0,
                        smoothing: i[5] != 0.0,
                        multiplayer: i[6] > 1.0,
                        rollangle: i[7],
                        rollspeed: i[8],
                        water_wave: i[11],
                        simvel: v3(12),
                        simorg: v3(15),
                        viewheight: v3(18),
                        cl_viewangles: v3(21),
                        crosshairangle: v3(24),
                        punchangle: v3(27),
                        shake_origin: v3(30),
                        shake_roll: i[33],
                        contents: &|p| if p.z < surface { CONTENTS_WATER } else { -1 },
                    },
                    &cvars,
                );
                let got: Vec<f32> = [got.eye, got.angles, got.gun_origin, got.gun_angles]
                    .iter()
                    .flat_map(|v| v.to_array())
                    .chain([got.bob])
                    .collect();
                assert_eq!(f.want.len(), got.len());
                for (k, (g, w)) in got.iter().zip(&f.want).enumerate() {
                    assert!(
                        (g - w).abs() <= 1e-4 * (1.0 + w.abs() * 0.002),
                        "{name} frame {n} value {k}: got {g}, original {w}"
                    );
                }
                frames += 1;
            }
        }
        assert_eq!(frames, 340);
    }

    #[test]
    fn the_bob_clock_runs_in_the_air_and_stops_only_with_the_client_time() {
        // The original's values for 250 units/s and 10 ms frames.
        let want = [0.887_303_4, 1.023_760_3, 1.158_529_4, 1.290_779_7];
        let vel = Vec3::new(250.0, 0.0, 0.0);
        let mut state = BobState::default();
        for (i, w) in want.iter().enumerate() {
            let time = 1.01 + i as f32 * 0.01;
            let bob = state.calc(0.01, time, vel, &BobParams::default());
            assert!((bob - w).abs() < 1e-5, "{bob} vs {w}");
            assert_eq!(state.calc(0.01, time, vel, &BobParams::default()), bob);
        }
        assert!((state.bobtime() - 0.04).abs() < 1e-6);
        // Extreme cvars stay finite.
        for cl_bobup in [0.0, 1.0] {
            let p = BobParams {
                cl_bobup,
                ..BobParams::default()
            };
            for i in 0..100 {
                assert!(calc_bob(f64::from(i) * 0.013, vel, &p).is_finite());
            }
        }
    }

    #[test]
    fn roll_follows_the_sideways_speed_up_to_the_server_limit() {
        assert!((calc_roll(0.0, Vec3::new(0.0, -300.0, 0.0), 2.0, 200.0) - 2.0).abs() < 1e-5);
        assert!((calc_roll(0.0, Vec3::new(0.0, -100.0, 0.0), 2.0, 200.0) - 1.0).abs() < 1e-5);
        assert!((calc_roll(0.0, Vec3::new(0.0, 100.0, 0.0), 2.0, 200.0) + 1.0).abs() < 1e-5);
        assert_eq!(calc_roll(0.0, Vec3::ZERO, 0.0, 0.0), 0.0);
    }

    #[test]
    fn stairs_and_teleports_lag_at_most_18_units_and_never_snap() {
        let mut s = StairSmoothState::default();
        let mut t = 10.0;
        let mut step = |z: f32, ground: bool, mover: bool| {
            t += 0.01;
            s.offset(z, ground, mover, t)
        };
        assert_eq!(step(-10.0, true, false), 0.0);
        assert!((step(6.0, true, false) + 14.5).abs() < 1e-3);
        assert!((step(22.0, true, false) + 18.0).abs() < 1e-3);
        assert!((step(322.0, true, false) + 18.0).abs() < 1e-3, "teleport");
        assert!((step(322.0, true, false) + 16.5).abs() < 1e-3);
        assert_eq!(step(322.0, false, false), 0.0);
        assert_eq!(step(330.0, true, true), 0.0);
        assert_eq!(step(300.0, true, false), 0.0);
    }

    #[test]
    fn viewmodel_lag_and_shake_behave_smoothly() {
        let mut lag = ViewModelLagState::default();
        assert_eq!(lag.update(Vec3::X, 0.016, 1.0), Vec3::ZERO);
        let off = lag.update(Vec3::new(0.8, 0.6, 0.0), 0.016, 1.0);
        assert!(off.length() > 0.0 && off.length() <= 1.5);

        let mut shake = ScreenShake::default();
        shake.message(4096 * 4, 4096, 256 * 2, 10.0);
        let mut rng = cs_clientcore::tempents::FxRandom::new(7);
        shake.update(10.25, 0.016, &mut rng);
        let (off, roll) = calc_screen_shake(&shake);
        assert!(off.length() > 0.0 || roll.abs() > 0.0);
        shake.update(12.0, 0.016, &mut rng);
        let (off_end, roll_end) = calc_screen_shake(&shake);
        assert_eq!((off_end, roll_end), (Vec3::ZERO, 0.0));
    }

    #[test]
    fn screen_fade_works() {
        let fade_in = ScreenFade {
            duration: 4096 * 2,
            hold_time: 4096,
            flags: FFADE_MODULATE,
            color: [255, 128, 0, 200],
            started_at: 5.0,
        };
        let ev = evaluate_screen_fade(Some(&fade_in), 5.5).expect("hold");
        assert!(ev.modulate);
        // Multiplicative: `(200 * (c - 255) + 65025) >> 8` per channel, alpha 1.
        assert_eq!(ev.rgba[3], 1.0);
        assert!((ev.rgba[0] - 255.0 / 255.0).abs() < 1e-3 || ev.rgba[0] > 0.99);
        assert!((ev.rgba[1] - (((200 * (128 - 255) + 65025) >> 8) as f32 / 255.0)).abs() < 1e-3);
        assert!((ev.rgba[2] - (((200 * (0 - 255) + 65025) >> 8) as f32 / 255.0)).abs() < 1e-3);
        assert!(evaluate_screen_fade(Some(&fade_in), 9.0).is_none());

        let fade_out = ScreenFade {
            duration: 4096,
            hold_time: 0,
            flags: FFADE_OUT | FFADE_STAYOUT,
            color: [0, 0, 0, 255],
            started_at: 1.0,
        };
        let stayout = evaluate_screen_fade(Some(&fade_out), 100.0).expect("stayout");
        assert!((stayout.rgba[3] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn view_idle_and_viewmodel_angles_match_goldsrc_cycles() {
        let t = 1.0f32;
        let idle = calc_view_idle(t, 2.0);
        assert!((idle.roll - 2.0 * (0.5f32).sin() * 0.1).abs() < 1e-5);
        assert!((idle.pitch - 2.0 * (1.0f32).sin() * 0.3).abs() < 1e-5);
        assert!((idle.yaw - 2.0 * (2.0f32).sin() * 0.3).abs() < 1e-5);

        let (vm_yaw, vm_pitch, vm_roll) = calc_viewmodel_angles(90.0, 10.0, 1.0, 2.0, idle);
        assert!((vm_yaw - (90.0 - (idle.yaw + 1.0))).abs() < 1e-5);
        assert!((vm_pitch - (10.0 + 0.6 + idle.pitch * 0.5)).abs() < 1e-5);
        assert!((vm_roll - (1.0 - (idle.roll + 2.0))).abs() < 1e-5);
    }

    /// GAP-145: retail never mirrors the idle/bob angles for `cl_righthand` (client.dll's only
    /// readers of the cvar are the weapon-event shell offsets and `StudioDrawModel` /
    /// `StudioSetupBones`, which flip the model's local Y). So for the same view angles the two
    /// hands share the rotation and position and differ only by that local-Y mirror.
    #[test]
    fn gap_145_hands_share_idle_bob_rotation_and_differ_only_by_the_local_y_mirror() {
        use crate::render::mdl_renderer::viewmodel_transform_with_angles;
        let idle = calc_view_idle(3.7, 2.0);
        let (yaw, pitch, roll) = calc_viewmodel_angles(40.0, -12.0, 3.0, 4.5, idle);
        let eye = Vec3::new(10.0, -20.0, 64.0);
        let left = viewmodel_transform_with_angles(eye, yaw, pitch, roll, Vec3::ZERO, false);
        let right = viewmodel_transform_with_angles(eye, yaw, pitch, roll, Vec3::ZERO, true);
        let close = |a: glam::Vec4, b: glam::Vec4| (a - b).abs().max_element() < 1e-5;
        assert!(close(left.x_axis, right.x_axis));
        assert!(close(left.z_axis, right.z_axis));
        assert!(close(left.w_axis, right.w_axis), "same origin");
        assert!(close(left.y_axis, -right.y_axis), "Y is the mirrored axis");
    }

    #[test]
    fn gap_155_fade_alpha_follows_hw_dll_formula() {
        // FFADE_IN: hold 1 s at full alpha, then linear to 0 over 2 s.
        let f = ScreenFade {
            duration: 2 * 4096,
            hold_time: 4096,
            flags: 0,
            color: [255, 0, 0, 200],
            started_at: 10.0,
        };
        let a = |t: f64| evaluate_screen_fade(Some(&f), t).map_or(0.0, |e| e.rgba[3] * 255.0);
        assert!((a(10.5) - 200.0).abs() < 1.5);
        assert!((a(12.0) - 100.0).abs() < 1.5);
        assert_eq!(a(13.5), 0.0);
        // FFADE_LONGFADE reads duration / hold as 8.8: 512/256 = 2 s, 256/256 = 1 s.
        let long = ScreenFade {
            duration: 512,
            hold_time: 256,
            flags: FFADE_LONGFADE,
            ..f
        };
        let l = |t: f64| evaluate_screen_fade(Some(&long), t).map_or(0.0, |e| e.rgba[3] * 255.0);
        assert!((l(12.0) - 100.0).abs() < 1.5);
        assert_eq!(l(13.5), 0.0);
        // FFADE_OUT | FFADE_STAYOUT ramps up over the duration, then stays at full alpha.
        let out = ScreenFade {
            duration: 4096,
            hold_time: 0,
            flags: FFADE_OUT | FFADE_STAYOUT,
            ..f
        };
        let o = |t: f64| evaluate_screen_fade(Some(&out), t).map_or(0.0, |e| e.rgba[3] * 255.0);
        assert_eq!(o(10.0), 0.0);
        assert!((o(10.5) - 100.0).abs() < 1.5);
        assert!((o(500.0) - 200.0).abs() < 1.0);
        // The retail engine has no purge flag: 0x10 changes nothing.
        let purge = ScreenFade { flags: 0x10, ..f };
        assert!(evaluate_screen_fade(Some(&purge), 10.5).is_some());
    }

    #[test]
    fn gap_155_modulate_fade_returns_a_per_channel_multiplier() {
        let f = ScreenFade {
            duration: 4096,
            hold_time: 4096,
            flags: FFADE_MODULATE,
            color: [0, 128, 255, 255],
            started_at: 0.0,
        };
        let e = evaluate_screen_fade(Some(&f), 0.5).unwrap();
        assert!(e.modulate);
        // alpha 255: (255 * (c - 255) + 65025) >> 8 = c * 255 / 256 (rounded down).
        assert_eq!(e.rgba[3], 1.0);
        assert_eq!(e.rgba[0], 0.0);
        assert!((e.rgba[1] - 127.0 / 255.0).abs() < 2.0 / 255.0);
        assert!(e.rgba[2] > 0.99);
    }
}
