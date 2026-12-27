//! Input to `clc_move`: the held actions and the view angles become one `usercmd`, and the
//! console commands that only the server understands become `clc_stringcmd`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use cs_clientcore::ConsoleCommand;
use cs_proto48::delta::GoldSrcUserCmd;
use glam::Vec3;

/// `IN_*` button bits (`in_buttons.h`).
pub mod button {
    pub const ATTACK: u16 = 1 << 0;
    pub const JUMP: u16 = 1 << 1;
    pub const DUCK: u16 = 1 << 2;
    pub const FORWARD: u16 = 1 << 3;
    pub const BACK: u16 = 1 << 4;
    pub const USE: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 7;
    pub const RIGHT: u16 = 1 << 8;
    pub const MOVELEFT: u16 = 1 << 9;
    pub const MOVERIGHT: u16 = 1 << 10;
    pub const ATTACK2: u16 = 1 << 11;
    pub const RELOAD: u16 = 1 << 13;
    pub const ALT1: u16 = 1 << 14;
    pub const SCORE: u16 = 1 << 15;
}

/// What the player holds down this frame.
#[derive(Debug, Clone, Default)]
pub struct Held<'a> {
    pub actions: Option<&'a HashSet<String>>,
    /// Same-frame `+action` impulse latch (`kbutton_t` down-impulse bit): contributes its
    /// `button::*` bit to the next `build_usercmd` even if `-action` already arrived in the
    /// same frame (e.g. scroll-wheel `+jump` / `-jump`).
    pub impulse_actions: Option<&'a HashSet<String>>,
    /// The actions let go of since the last command (`kbutton_t` up-impulse bit).
    pub released_actions: Option<&'a HashSet<String>>,
    pub mouse1: bool,
    pub mouse2: bool,
    /// What the mouse adds to the move of the keys: forward, side, up.
    pub mouse_move: Vec3,
}

impl Held<'_> {
    /// The key is down now.
    fn down(&self, name: &str) -> bool {
        self.actions.is_some_and(|a| a.contains(name))
    }

    /// The key is down or was pressed since the last command.
    fn on(&self, name: &str) -> bool {
        self.down(name) || self.impulse_actions.is_some_and(|a| a.contains(name))
    }

    fn key_state(&self, name: &str) -> f32 {
        let has = |set: Option<&HashSet<String>>| set.is_some_and(|a| a.contains(name));
        key_state(
            self.down(name),
            has(self.impulse_actions),
            has(self.released_actions),
        )
    }
}

/// `CL_KeyState` (client.dll `0x1005a570`): the part of the frame a key counts as held. A key
/// that went down in it counts half, one that went up not at all.
fn key_state(down: bool, pressed: bool, released: bool) -> f32 {
    match (pressed, released, down) {
        (false, false, true) => 1.0,
        (true, false, true) => 0.5,
        (true, true, true) => 0.75,
        (true, true, false) => 0.25,
        (_, _, false) | (false, true, true) => 0.0,
    }
}

/// Windows `WHEEL_DELTA` equivalent in `MouseScrollDelta::PixelDelta` pixels per wheel notch.
pub const WHEEL_PIXELS_PER_NOTCH: f32 = 120.0;

/// Accumulates a wheel delta (`LineDelta` when `is_line_delta = true`, or `PixelDelta` at
/// `120.0` px/notch when `false`) and returns the signed notch count
/// (`> 0` = `"mwheelup"`, `< 0` = `"mwheeldown"`).
pub fn accumulate_wheel_notches(accum: &mut f32, delta_y: f32, is_line_delta: bool) -> i32 {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return 0;
    }
    let step = if is_line_delta {
        1.0
    } else {
        WHEEL_PIXELS_PER_NOTCH
    };
    *accum += delta_y;
    let mut notches = 0i32;
    while *accum >= step {
        *accum -= step;
        notches += 1;
    }
    while *accum <= -step {
        *accum += step;
        notches -= 1;
    }
    notches
}

/// Which presses reach the game while menus come and go: `Key_Event` (hw.dll `0x101d7500`) for
/// keys, `IN_MouseEvent` (client.dll `0x10036970`) for mouse buttons.
///
/// A menu takes new presses, but what the game already holds stays held until the key itself goes
/// up: the player runs on while buying or chatting. The game does not see mouse buttons at all
/// while the cursor is out, and compares them again at the next button event after that.
#[derive(Debug, Clone, Default)]
pub struct KeyFlow {
    /// The game has seen them go down (`key_repeats`).
    down: HashSet<String>,
    /// They went down in a menu, which then also takes their release.
    in_menu: HashSet<String>,
    /// The mouse buttons that are down, and those the game knows of (`mouse_oldbuttonstate`).
    buttons: BTreeSet<String>,
    seen_buttons: BTreeSet<String>,
    /// The buttons whose click under way, or whose next one, the game never hears of.
    unheard: BTreeSet<String>,
    focus: Focus,
}

/// What the window told of its focus; a browser tells nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    Untold,
    Lost,
    /// It came with the events that are being handled.
    Gained,
    Held,
}

impl KeyFlow {
    /// Whether the game has the key down.
    pub fn is_down(&self, name: &str) -> bool {
        self.down.contains(name)
    }

    /// A key goes down (`pressed`, also every repeat of the keyboard) or up while a menu has the
    /// keys (`menu`) or not. Returns the press or release the game runs the binding for.
    pub fn key(&mut self, name: &str, pressed: bool, menu: bool) -> Option<bool> {
        // The keys that scroll the console run their binding again with every repeat.
        const REPEATING: [&str; 6] = ["backspace", "pause", "pgup", "pgdn", "kp_pgup", "kp_pgdn"];
        if !pressed {
            self.down.remove(name);
            let menus = self.in_menu.remove(name);
            return (!menu || !menus).then_some(false);
        }
        if menu {
            if !self.down.contains(name) {
                self.in_menu.insert(name.to_string());
            }
            return None;
        }
        let first = self.down.insert(name.to_string());
        (first || REPEATING.contains(&name)).then_some(true)
    }

    /// The window loses the focus: every key goes up. Returns those the game holds. Mouse buttons
    /// stay as they are until the focus comes back.
    pub fn focus_lost(&mut self) -> Vec<String> {
        self.focus = Focus::Lost;
        self.in_menu.clear();
        let mut held: Vec<_> = self.down.drain().collect();
        held.sort_unstable();
        held
    }

    /// The window gets the focus: the mouse buttons count as released, also those that are down.
    /// Returns what the game hears of.
    pub fn focus_gained(&mut self, menu: bool) -> Vec<(String, bool)> {
        self.focus = Focus::Gained;
        self.buttons.clear();
        self.unheard.clear();
        self.heard_buttons(menu)
    }

    /// The events that came along with the focus are over.
    pub fn focus_settled(&mut self) {
        if self.focus == Focus::Gained {
            self.focus = Focus::Held;
        }
    }

    /// A mouse button goes down or up. Returns what the game hears of, by button.
    ///
    /// SDL keeps the click from the game that gives the window its focus. It takes a button that
    /// is down when the focus comes for such a click, misses its release, and so swallows the next
    /// click.
    pub fn button(&mut self, name: &str, pressed: bool, menu: bool) -> Vec<(String, bool)> {
        if self.focus == Focus::Lost {
            return Vec::new();
        }
        if pressed {
            if self.focus == Focus::Gained {
                self.unheard.insert(name.to_string());
            }
            if self.unheard.contains(name) {
                return Vec::new();
            }
            self.buttons.insert(name.to_string());
        } else if self.unheard.remove(name) {
            return Vec::new();
        } else if !self.buttons.remove(name) && self.focus != Focus::Untold {
            self.unheard.insert(name.to_string());
        }
        self.heard_buttons(menu)
    }

    /// Compares the mouse buttons with what the game knows of them.
    fn heard_buttons(&mut self, menu: bool) -> Vec<(String, bool)> {
        if menu {
            return Vec::new();
        }
        let changed = self.buttons.symmetric_difference(&self.seen_buttons);
        let heard = changed
            .map(|b| (b.clone(), self.buttons.contains(b)))
            .collect();
        self.seen_buttons.clone_from(&self.buttons);
        heard
    }
}

/// Quake/GoldSrc `kbutton_t` held + same-frame down-impulse state (`state & 1` and `state & 2`)
/// and wheel accumulators (`IN_MWheelEvent` / `Key_Event` in Xash3D FWGS
/// `engine/client/input/input.c` & `in_keys.c`, read 2026-11-25).
#[derive(Debug, Clone, Default)]
pub struct InputActionState {
    pub active_actions: HashSet<String>,
    pub impulse_actions: HashSet<String>,
    pub released_actions: HashSet<String>,
    /// The two keys that can hold an action at once (`kbutton_t::down`), 0 for none.
    keys: HashMap<String, [i32; 2]>,
    pub flow: KeyFlow,
    pub wheel_line_accum: f32,
    pub wheel_pixel_accum: f32,
    /// Mouse look was switched off with `-mlook`. The engine runs `+mlook` at startup
    /// (`hw.dll` `0x1021f290`), so it is on unless the user says otherwise.
    pub mlook_off: bool,
}

impl InputActionState {
    /// Presses or lets go of `+name` by what is no key of the engine (a touch, a pad button):
    /// setting both held and down-impulse, or clearing held while leaving any same-frame
    /// down-impulse latched until consumed.
    pub fn apply_action_input(&mut self, name: impl Into<String>, pressed: bool) {
        const NO_KEY: i32 = -2;
        self.apply_key_input(name, pressed, Some(NO_KEY));
    }

    /// `KeyDown` and `KeyUp` (client.dll `0x1005b1f0`, `0x1005b260`) for `+name` and `-name` with
    /// the number of the key behind it. Either of two keys holds the action; the command without
    /// a number lets go of both and forgets a press that no command has seen yet.
    pub fn apply_key_input(&mut self, name: impl Into<String>, pressed: bool, key: Option<i32>) {
        let mut name = name.into();
        if name == "score" {
            name = "showscores".into();
        }
        if name == "mlook" {
            self.mlook_off = !pressed;
        }
        let keys = self.keys.entry(name.clone()).or_default();
        if pressed {
            let key = key.unwrap_or(-1);
            if keys.contains(&key) {
                return;
            }
            let Some(free) = keys.iter_mut().find(|k| **k == 0) else {
                return;
            };
            *free = key;
            if self.active_actions.insert(name.clone()) {
                self.impulse_actions.insert(name);
            }
        } else if let Some(key) = key {
            let Some(held) = keys.iter_mut().find(|k| **k == key) else {
                return;
            };
            *held = 0;
            if *keys == [0; 2] && self.active_actions.remove(&name) {
                self.released_actions.insert(name);
            }
        } else {
            *keys = [0; 2];
            self.active_actions.remove(&name);
            self.impulse_actions.remove(&name);
            self.released_actions.insert(name);
        }
    }

    fn key_state(&self, name: &str) -> f32 {
        key_state(
            self.active_actions.contains(name),
            self.impulse_actions.contains(name),
            self.released_actions.contains(name),
        )
    }

    /// Whether mouse look or a key holds the pitch in this frame (`V_StopPitchDrift`).
    pub fn looks_up_or_down(&self) -> bool {
        !self.mlook_off
            || self.active_actions.contains("klook")
            || self.key_state("lookup") != 0.0
            || self.key_state("lookdown") != 0.0
    }

    pub fn held(&self, capture: bool) -> Held<'_> {
        Held {
            actions: capture.then_some(&self.active_actions),
            impulse_actions: capture.then_some(&self.impulse_actions),
            released_actions: capture.then_some(&self.released_actions),
            ..Held::default()
        }
    }

    /// `+attack` is held or was tapped since the last command.
    pub fn attack_down(&self) -> bool {
        self.active_actions.contains("attack") || self.impulse_actions.contains("attack")
    }

    /// `CL_ResetButtonBits`: the button counts as released until it is pressed again.
    pub fn release_attack(&mut self) {
        self.active_actions.remove("attack");
        self.impulse_actions.remove("attack");
    }

    pub fn consume_impulses(&mut self) {
        self.impulse_actions.clear();
        self.released_actions.clear();
    }

    /// Lets go of everything, as when a session ends.
    pub fn clear(&mut self) {
        self.flow = KeyFlow::default();
        self.active_actions.clear();
        self.impulse_actions.clear();
        self.released_actions.clear();
        self.keys.clear();
        self.wheel_line_accum = 0.0;
        self.wheel_pixel_accum = 0.0;
    }

    /// Applies keyboard turn/pitch binds (`+left`, `+right`, `+lookup`, `+lookdown`, and
    /// `+klook` forward/back) using `cl_yawspeed`, `cl_pitchspeed`, and `cl_anglespeedkey`, the
    /// way `CL_CreateMove` (client.dll `0x1005b320`) does: the speeds count from 50 to 250, and
    /// during `+strafe` the turn keys move instead ([`build_usercmd`]).
    pub fn apply_keyboard_angles(
        &self,
        camera: &mut crate::camera::Camera,
        p: &KeyboardLookParams,
    ) {
        self.turn_by_keyboard(camera, p);
        camera.yaw_deg = camera.yaw_deg.rem_euclid(360.0);
    }

    /// [`Self::apply_keyboard_angles`] for callers that put the yaw on the retail grid next
    /// ([`crate::camera::Camera::snap_yaw_to_grid`]), which also wraps it.
    pub fn turn_by_keyboard(&self, camera: &mut crate::camera::Camera, p: &KeyboardLookParams) {
        if !p.dt.is_finite() || p.dt <= 0.0 {
            return;
        }
        let time = if self.active_actions.contains("speed") {
            p.dt * finite_or_zero(p.anglespeedkey)
        } else {
            p.dt
        };
        let speed = |v: f32| finite_or_zero(v).clamp(50.0, 250.0) * time;
        if !self.active_actions.contains("strafe") {
            let yaw = finite_or_zero(camera.yaw_deg);
            let step = speed(p.yawspeed);
            let turned = yaw - self.key_state("right") * step;
            camera.yaw_deg = self.key_state("left") * step + turned;
        }
        let step = speed(p.pitchspeed);
        let old = finite_or_zero(camera.pitch_deg);
        let mut pitch = old;
        if self.active_actions.contains("klook") {
            pitch -= self.key_state("forward") * step;
            pitch += self.key_state("back") * step;
        }
        pitch -= step * self.key_state("lookup");
        pitch += step * self.key_state("lookdown");
        if pitch != old {
            let limit = |v: f32| {
                if v.is_finite() {
                    v.clamp(1.0, 89.9)
                } else {
                    89.0
                }
            };
            pitch = pitch.clamp(-limit(p.pitch_up), limit(p.pitch_down));
        }
        camera.pitch_deg = pitch;
    }

    /// Accumulates a wheel delta (`LineDelta` when `is_line_delta`, else `PixelDelta` at
    /// `120.0` px/notch) and returns the signed notch count (`> 0` up, `< 0` down).
    pub fn accumulate_wheel(&mut self, delta_y: f32, is_line_delta: bool) -> i32 {
        let accum = if is_line_delta {
            &mut self.wheel_line_accum
        } else {
            &mut self.wheel_pixel_accum
        };
        accumulate_wheel_notches(accum, delta_y, is_line_delta)
    }
}

/// Keyboard turn and look rates (`cl_yawspeed`, `cl_pitchspeed`, `cl_anglespeedkey`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyboardLookParams {
    pub dt: f32,
    pub yawspeed: f32,
    pub pitchspeed: f32,
    pub anglespeedkey: f32,
    pub pitch_up: f32,
    pub pitch_down: f32,
}

impl Default for KeyboardLookParams {
    fn default() -> Self {
        Self {
            dt: 0.01,
            yawspeed: 210.0,
            pitchspeed: 225.0,
            anglespeedkey: 0.67,
            pitch_up: 89.0,
            pitch_down: 89.0,
        }
    }
}

/// The move speeds of the client cvars (`cl_forwardspeed`, `cl_backspeed`, `cl_sidespeed`,
/// `cl_upspeed`), the factor `+speed` (walk) applies (`cl_movespeedkey`), and the speed the server
/// allows the player with the weapon in hand (`GetClientMaxspeed`, 0 for no limit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveSpeeds {
    pub forward: f32,
    pub back: f32,
    pub side: f32,
    pub up: f32,
    pub walk_key: f32,
    pub max: f32,
}

impl Default for MoveSpeeds {
    fn default() -> Self {
        Self {
            forward: 400.0,
            back: 400.0,
            side: 400.0,
            up: 320.0,
            walk_key: 0.52,
            max: 0.0,
        }
    }
}

/// What a frame's usercmd carries besides the held keys.
#[derive(Debug, Clone, Copy, Default)]
pub struct CmdParams {
    pub msec: u8,
    pub lerp_msec: i16,
    /// Sent once (`impulse 201`, the spray; `impulse 100`, the flashlight).
    pub impulse: u8,
    /// The player is dead or the map is over, which counts as asking for the scoreboard.
    pub score: bool,
    /// `joystick 1`: the buttons for forward and back also follow the move itself.
    pub joystick: bool,
}

/// Seconds and milliseconds of a command of the even clock (`cl_cmd_100hz`).
pub const EVEN_CMD_SECS: f64 = 0.01;
pub const EVEN_CMD_MSEC: u8 = 10;
/// Seconds two times may differ by and still be the same one: sums of many short frames.
const SAME_TIME: f64 = 1e-7;

/// The frame time of the usercmds in whole milliseconds, without drift: the part of a frame
/// that is not a whole millisecond is carried into the next one. Also the interpolation amount
/// the commands announce (`lerp_msec`).
///
/// With `cl_cmd_100hz` the commands do not follow the frames: an even clock makes one every 10 ms,
/// as a client does that runs at exactly 100 frames a second.
#[derive(Debug, Clone)]
pub struct CmdClock {
    carry: f64,
    interp_amount: f32,
    /// Seconds since the last command of the even clock.
    since_even: f64,
}

impl Default for CmdClock {
    fn default() -> Self {
        Self {
            carry: 0.0,
            interp_amount: 0.1,
            since_even: 0.0,
        }
    }
}

impl CmdClock {
    /// Starts the frame time over for a new connection. The interpolation amount stays: retail
    /// sets it once, at startup.
    pub fn restart(&mut self) {
        *self = Self {
            interp_amount: self.interp_amount,
            ..Self::default()
        };
    }

    /// The milliseconds of a frame of `dt` seconds, 0 to 255 (`hw.dll:FUN_101a3a40`,
    /// `0x101a3f65`: clamps `cmd.msec` at `255` instead of `100`, allows 0 ms on
    /// sub-millisecond frames while banking the remainder, and drops excess after hitches).
    pub fn msec(&mut self, dt: f64) -> u8 {
        if !dt.is_finite() || dt <= 0.0 {
            return 0;
        }
        let total = self.carry + dt * 1000.0;
        let ms = total.floor().clamp(0.0, 255.0);
        self.carry = if total > 255.0 {
            0.0
        } else {
            (total - ms).clamp(0.0, 1.0)
        };
        ms as u8
    }

    /// The next command of the even clock within the coming `seconds`: how far away it is, and the
    /// clock is there then. `None`, and nothing has happened, when it comes later. One that falls
    /// on the very end is in the time only with `to_end`.
    pub fn next_even(&mut self, seconds: f64, to_end: bool) -> Option<f64> {
        let wait = self.even_wait();
        let last = if to_end { SAME_TIME } else { -SAME_TIME };
        (wait <= seconds + last).then(|| {
            self.since_even = 0.0;
            wait
        })
    }

    /// Seconds to the next command of the even clock.
    pub fn even_wait(&self) -> f64 {
        EVEN_CMD_SECS - self.since_even
    }

    /// `seconds` without a command of the even clock go by.
    pub fn pass_even(&mut self, seconds: f64) {
        if seconds.is_finite() {
            self.since_even += seconds;
        }
    }

    /// How much of the way to the next command of the even clock is over, 0 to 1.
    pub fn even_share(&self) -> f64 {
        (self.since_even / EVEN_CMD_SECS).clamp(0.0, 1.0)
    }

    /// Every frame is a command again: the even clock starts over when it is next asked for.
    pub fn stop_even(&mut self) {
        self.since_even = 0.0;
    }

    /// `cmd->lerp_msec` of `CL_ComputeClientInterpolationAmount` (Xash3D FWGS
    /// `engine/client/cl_main.c`, read 2026-11-24): `interp` is `ex_interp` already bounded by
    /// the update rate and `MAX_EX_INTERP` (`InterpSettings::interp`); the amount drifts to it
    /// by at most `frametime * 0.05` a frame (`CL_DriftInterpolationAmount`), truncated
    /// to milliseconds (`hw.dll` `0x101a3a40`) and kept in 0..=100. It starts at 0.1.
    pub fn lerp_msec(&mut self, interp: f32, frametime: f32) -> i16 {
        let safe_interp = if interp.is_finite() { interp } else { 0.1 };
        let goal = (safe_interp * 1000.0).trunc() / 1000.0;
        if goal != self.interp_amount {
            let safe_dt = if frametime.is_finite() {
                frametime.max(0.0)
            } else {
                0.0
            };
            let max_move = safe_dt * 0.05;
            let diff = goal - self.interp_amount;
            if diff.abs() <= max_move {
                self.interp_amount = goal;
            } else {
                self.interp_amount += max_move.copysign(diff);
            }
        }
        ((self.interp_amount * 1000.0) as i32).clamp(0, 100) as i16
    }
}

/// What the frame loop does next (see [`FramePacer::poll`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// The frame is due. The pacer has taken the given time as its start.
    Run,
    /// Almost due: handle events and ask again at once.
    Poll,
    /// Far from due: nothing to do before this moment, except events.
    SleepUntil(Instant),
}

/// The frame time the game sees for a frame that took `elapsed` (`host_frametime`, hw.dll
/// `0x101d43d0`): scaled first, then capped.
pub fn frame_seconds(elapsed: Duration, timescale: f32) -> f64 {
    (elapsed.as_secs_f64() * f64::from(timescale)).clamp(SHORTEST_FRAME, cs_local::MAX_FRAME_SECS)
}

/// Seconds of the shortest frame the game sees.
const SHORTEST_FRAME: f64 = 0.0001;

/// The part of the connection state the frame rate rules look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostState {
    Disconnected,
    Connecting,
    Active,
}

/// The frame rate of the retail filter (`hw.dll` `0x101d43d0`), its rules in their order.
/// `fps_max 0` is not unlimited: it ends at 0.5, or 20 with more than one player slot.
pub fn effective_fps_limit(
    fps_max: f32,
    fps_override: bool,
    gl_vsync: bool,
    state: HostState,
    max_clients: u8,
) -> f32 {
    let mut fps = fps_max;
    if state == HostState::Connecting {
        fps = 31.0;
    }
    fps = fps.max(0.5);
    if !fps_override {
        fps = fps.min(100.0);
    }
    if max_clients > 1 {
        fps = fps.max(20.0);
    }
    if gl_vsync && !fps_override {
        fps = 100.0;
    }
    fps
}

/// The frame rate limit in the game with the even clock (`cl_cmd_100hz 1`), where the movement
/// does not need one; `None` for none. The config files of the original hold `fps_max 100` and
/// `fps_override 0`, so that pair is nobody's wish; every other number is one, with or without
/// `fps_override`. 0 is no limit, as people type it, and the original's floor stays. Vertical sync
/// has no part in it: the screen holds the pictures by itself.
pub fn even_clock_fps_limit(fps_max: f32, fps_override: bool, max_clients: u8) -> Option<f32> {
    let no_wish = fps_max == 100.0 && !fps_override;
    if no_wish || fps_max.is_nan() || fps_max <= 0.0 {
        return None;
    }
    Some(fps_max.max(if max_clients > 1 { 20.0 } else { 0.5 }))
}

/// The frame filter of retail `Host_FilterTime` (`hw.dll` `0x101d43d0`): a frame runs once
/// `timescale / (fps + 0.5)` has passed since the previous one started, and that start becomes
/// "now", so lateness is not made up. Retail spins for the whole wait. This one lets the caller
/// sleep while more than [`FramePacer::SLEEP_MARGIN`] is left and spins the rest, so an
/// oversleeping timer cannot move the frame. It reads no clock: the caller passes the time.
#[derive(Debug, Clone)]
pub struct FramePacer {
    frame_start: Instant,
    next_start: Instant,
}

impl FramePacer {
    pub const SLEEP_MARGIN: Duration = Duration::from_millis(2);

    pub fn new(now: Instant) -> Self {
        Self {
            frame_start: now,
            next_start: now,
        }
    }

    /// The shortest frame at `fps`.
    pub fn target(fps: f32, timescale: f32) -> Duration {
        Duration::from_secs_f64(f64::from(timescale) / (f64::from(fps) + 0.5))
    }

    /// The shortest frame without a limit: under it [`frame_seconds`] counts more time than passed.
    pub fn no_limit(timescale: f32) -> Duration {
        Duration::from_secs_f64(SHORTEST_FRAME / f64::from(timescale))
    }

    /// When the frame after the one that was last let go may start.
    pub fn next_start(&self) -> Instant {
        self.next_start
    }

    pub fn poll(&mut self, now: Instant, target: Duration) -> Pace {
        let deadline = self.frame_start + target;
        if now >= deadline {
            self.frame_start = now;
            self.next_start = now + target;
            Pace::Run
        } else if deadline - now > Self::SLEEP_MARGIN {
            Pace::SleepUntil(deadline - Self::SLEEP_MARGIN)
        } else {
            Pace::Poll
        }
    }
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// The move of `CL_CreateMove` (client.dll `0x1005b320`): forward, side and up from the keys and
/// the mouse, cut down to the speed the server allows, and only then slowed down for walking.
fn wish_move(held: &Held<'_>, speeds: &MoveSpeeds) -> Vec3 {
    let key = |on: &str, speed: f32| held.key_state(on) * finite_or_zero(speed);
    let mut wish = Vec3::ZERO;
    if held.down("strafe") {
        wish.y += key("right", speeds.side);
        wish.y -= key("left", speeds.side);
    }
    wish.y += key("moveright", speeds.side);
    wish.y -= key("moveleft", speeds.side);
    // +moveup / +movedown: swimming and ladders (jump and duck are buttons).
    wish.z += key("moveup", speeds.up);
    wish.z -= key("movedown", speeds.up);
    if !held.down("klook") {
        wish.x += key("forward", speeds.forward);
        wish.x -= key("back", speeds.back);
    }
    wish += held.mouse_move;
    let (length, max) = (wish.length(), finite_or_zero(speeds.max));
    if max != 0.0 && length > max {
        wish *= max / length;
    }
    if held.down("speed") {
        wish *= finite_or_zero(speeds.walk_key).min(0.52);
    }
    wish
}

/// One usercmd.
pub fn build_usercmd(
    held: &Held<'_>,
    view_angles: Vec3,
    p: CmdParams,
    speeds: &MoveSpeeds,
) -> GoldSrcUserCmd {
    let mut buttons = 0u16;
    let mut set = |on: bool, bit: u16| {
        if on {
            buttons |= bit;
        }
    };
    // `CL_ButtonBits` (client.dll `0x1005a3c0`). A press that is over already still counts, but
    // not that of a move or turn key: asking for its part of the frame has used it up.
    set(held.mouse1 || held.on("attack"), button::ATTACK);
    set(held.mouse2 || held.on("attack2"), button::ATTACK2);
    set(held.on("jump"), button::JUMP);
    set(held.on("duck"), button::DUCK);
    set(held.down("forward"), button::FORWARD);
    set(held.down("back"), button::BACK);
    set(held.down("left"), button::LEFT);
    set(held.down("right"), button::RIGHT);
    set(held.down("moveleft"), button::MOVELEFT);
    set(held.down("moveright"), button::MOVERIGHT);
    set(held.on("use"), button::USE);
    set(held.on("reload"), button::RELOAD);
    set(held.on("alt1"), button::ALT1);
    set(p.score || held.on("showscores"), button::SCORE);

    let wish = wish_move(held, speeds);
    if p.joystick && wish.x != 0.0 {
        buttons |= if wish.x > 0.0 {
            button::FORWARD
        } else {
            button::BACK
        };
    }
    GoldSrcUserCmd {
        lerp_msec: p.lerp_msec,
        msec: p.msec,
        viewangles: Vec3::new(
            finite_or_zero(view_angles.x),
            finite_or_zero(view_angles.y),
            finite_or_zero(view_angles.z),
        ),
        forwardmove: wish.x,
        sidemove: wish.y,
        upmove: wish.z,
        lightlevel: 0,
        buttons,
        impulse: p.impulse,
        weaponselect: 0,
        impact_index: 0,
        impact_position: Vec3::ZERO,
    }
}

/// Where a console line the shell does not know goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleRoute {
    /// The connection's own console runs it (`cmd <text>` sends the text, `setinfo` changes
    /// the userinfo and tells the server).
    Local(String),
    /// A `clc_stringcmd` for the game, re-quoted as `Cmd_ForwardToServer` does.
    Server(String),
    /// Stays on this machine (passwords, config).
    Denied,
}

/// Routes the tokens of an unknown command. The deny list is checked again here, so no route
/// to the server bypasses it.
pub fn route_unknown(tokens: &[String]) -> ConsoleRoute {
    let Some(name) = tokens.first() else {
        return ConsoleRoute::Denied;
    };
    let lower = name.to_ascii_lowercase();
    if cs_cvar::is_never_forwarded(&lower) {
        return ConsoleRoute::Denied;
    }
    let cmd = ConsoleCommand {
        name: name.clone(),
        args: tokens[1..].to_vec(),
    };
    match lower.as_str() {
        "cmd" => ConsoleRoute::Local(format!("cmd {}", cmd.forward_text())),
        "setinfo" | "userinfo" => ConsoleRoute::Local(cmd.forward_text()),
        _ => ConsoleRoute::Server(cmd.forward_text()),
    }
}

/// Maps a W3C DOM `KeyboardEvent.code` physical key identifier (layout-independent across
/// `QWERTY`, Russian `ЙЦУКЕН`, AZERTY, etc.) to the canonical GoldSrc `bind` key name.
pub fn code_to_goldsrc(code: &str) -> Option<&'static str> {
    Some(match code {
        "KeyA" => "a",
        "KeyB" => "b",
        "KeyC" => "c",
        "KeyD" => "d",
        "KeyE" => "e",
        "KeyF" => "f",
        "KeyG" => "g",
        "KeyH" => "h",
        "KeyI" => "i",
        "KeyJ" => "j",
        "KeyK" => "k",
        "KeyL" => "l",
        "KeyM" => "m",
        "KeyN" => "n",
        "KeyO" => "o",
        "KeyP" => "p",
        "KeyQ" => "q",
        "KeyR" => "r",
        "KeyS" => "s",
        "KeyT" => "t",
        "KeyU" => "u",
        "KeyV" => "v",
        "KeyW" => "w",
        "KeyX" => "x",
        "KeyY" => "y",
        "KeyZ" => "z",
        "Comma" => ",",
        "Period" => ".",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Semicolon" => ";",
        "Quote" => "'",
        "Slash" => "/",
        "Backslash" => "\\",
        "Space" => "space",
        "Enter" => "enter",
        "NumpadEnter" => "kp_enter",
        "MetaLeft" | "MetaRight" => "win",
        "Backspace" => "backspace",
        "ControlLeft" | "ControlRight" => "ctrl",
        "ShiftLeft" | "ShiftRight" => "shift",
        "AltLeft" | "AltRight" => "alt",
        "Tab" => "tab",
        "CapsLock" => "capslock",
        "ArrowUp" => "uparrow",
        "ArrowDown" => "downarrow",
        "ArrowLeft" => "leftarrow",
        "ArrowRight" => "rightarrow",
        "Insert" => "ins",
        "Delete" => "del",
        "Home" => "home",
        "End" => "end",
        "PageUp" => "pgup",
        "PageDown" => "pgdn",
        "Digit0" => "0",
        "Digit1" => "1",
        "Digit2" => "2",
        "Digit3" => "3",
        "Digit4" => "4",
        "Digit5" => "5",
        "Digit6" => "6",
        "Digit7" => "7",
        "Digit8" => "8",
        "Digit9" => "9",
        "Numpad0" => "kp_ins",
        "Numpad1" => "kp_end",
        "Numpad2" => "kp_downarrow",
        "Numpad3" => "kp_pgdn",
        "Numpad4" => "kp_leftarrow",
        "Numpad5" => "kp_5",
        "Numpad6" => "kp_rightarrow",
        "Numpad7" => "kp_home",
        "Numpad8" => "kp_uparrow",
        "Numpad9" => "kp_pgup",
        "NumpadDecimal" => "kp_del",
        "NumpadAdd" => "kp_plus",
        "NumpadSubtract" => "kp_minus",
        "NumpadMultiply" => "kp_mul",
        "NumpadDivide" => "kp_slash",
        "F1" => "f1",
        "F2" => "f2",
        "F3" => "f3",
        "F4" => "f4",
        "F5" => "f5",
        "F6" => "f6",
        "F7" => "f7",
        "F8" => "f8",
        "F9" => "f9",
        "F10" => "f10",
        "F11" => "f11",
        "F12" => "f12",
        "Pause" => "pause",
        "Backquote" => "`",
        "Escape" => "escape",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// What the original did in a game on HLDS (`+attack` stuck until the next click included).
    #[test]
    fn menus_leave_held_keys_alone() {
        let mut f = KeyFlow::default();
        assert_eq!(f.key("w", true, false), Some(true));
        assert_eq!(f.key("w", true, false), None, "the keyboard repeats");
        // A menu opens: the player runs on until the key goes up.
        assert_eq!(f.key("w", true, true), None);
        assert_eq!(f.key("w", false, true), Some(false));
        // Pressed in the menu it does nothing, and its release there neither.
        assert_eq!(f.key("w", true, true), None);
        assert_eq!(f.key("w", false, true), None);
        // The menu closes while the keyboard repeats the key: the player starts to run.
        assert_eq!(f.key("w", true, true), None);
        assert_eq!(f.key("w", true, false), Some(true));
        assert_eq!(f.key("w", true, false), None);
        assert_eq!(f.key("w", false, false), Some(false));
        assert_eq!(f.key("pgup", true, false), Some(true));
        assert_eq!(f.key("pgup", true, false), Some(true));
    }

    /// What the original did on HLDS with the focus taken away and given back.
    #[test]
    fn the_focus_takes_keys_at_once_and_mouse_buttons_on_its_return() {
        let on = |b: &str| vec![(b.to_string(), true)];
        let off = |b: &str| vec![(b.to_string(), false)];
        let mut f = KeyFlow::default();
        assert_eq!(f.focus_gained(false), []);
        f.focus_settled();
        f.key("w", true, false);
        f.button("mouse1", true, false);
        assert_eq!(f.focus_lost(), ["w"], "the gun fires on");
        // The button goes up outside.
        assert_eq!(f.button("mouse1", false, false), []);
        assert_eq!(f.focus_gained(false), off("mouse1"));
        f.focus_settled();
        assert_eq!(f.key("w", true, false), Some(true), "the keyboard repeats");
        assert_eq!(f.button("mouse1", true, false), on("mouse1"));
        // It stays down all the time: the next click is lost, the one after it is not.
        assert_eq!(f.focus_lost(), ["w"]);
        assert_eq!(f.focus_gained(false), off("mouse1"));
        f.focus_settled();
        for heard in [false, true] {
            assert_eq!(f.button("mouse1", false, false), []);
            let click = if heard { on("mouse1") } else { vec![] };
            assert_eq!(f.button("mouse1", true, false), click);
            if heard {
                assert_eq!(f.button("mouse1", false, false), off("mouse1"));
                break;
            }
        }
        // The click that brings the window to the front.
        assert_eq!(f.focus_lost(), [""; 0]);
        assert_eq!(f.focus_gained(false), []);
        assert_eq!(f.button("mouse1", true, false), []);
        f.focus_settled();
        assert_eq!(f.button("mouse1", false, false), []);
        assert_eq!(f.button("mouse1", true, false), on("mouse1"));
    }

    /// A browser says nothing of the focus: a button that went down on the page counts there.
    #[test]
    fn a_stray_release_costs_no_click_in_a_browser() {
        let mut f = KeyFlow::default();
        assert_eq!(f.button("mouse1", false, false), []);
        let on = [("mouse1".to_string(), true)];
        assert_eq!(f.button("mouse1", true, false), on);
    }

    #[test]
    fn mouse_buttons_are_compared_when_the_cursor_is_gone() {
        let mut f = KeyFlow::default();
        let on = |b: &str| vec![(b.to_string(), true)];
        let off = |b: &str| vec![(b.to_string(), false)];
        assert_eq!(f.button("mouse1", true, false), on("mouse1"));
        // Let go in a menu: the gun fires on until the next click is over.
        assert_eq!(f.button("mouse1", false, true), []);
        assert_eq!(f.button("mouse1", true, false), []);
        assert_eq!(f.button("mouse1", false, false), off("mouse1"));
        // Any other button brings the news as well.
        assert_eq!(f.button("mouse1", true, false), on("mouse1"));
        assert_eq!(f.button("mouse1", false, true), []);
        let both = [off("mouse1"), on("mouse2")].concat();
        assert_eq!(f.button("mouse2", true, false), both);
        // A click in the menu that closes it on the press leaves nothing behind.
        assert_eq!(f.button("mouse1", true, true), []);
        assert_eq!(f.button("mouse1", false, false), []);
    }

    fn actions(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn params(msec: u8) -> CmdParams {
        CmdParams {
            msec,
            ..CmdParams::default()
        }
    }

    #[test]
    fn held_actions_become_buttons_and_moves() {
        let a = actions(&["forward", "moveleft", "jump", "attack"]);
        let held = Held {
            actions: Some(&a),
            ..Held::default()
        };
        let cmd = build_usercmd(
            &held,
            Vec3::new(10.0, 90.0, 0.0),
            params(10),
            &MoveSpeeds::default(),
        );
        assert_eq!(
            cmd.buttons,
            button::FORWARD | button::MOVELEFT | button::JUMP | button::ATTACK
        );
        assert_eq!(cmd.forwardmove, 400.0);
        assert_eq!(cmd.sidemove, -400.0);
        assert_eq!(cmd.viewangles, Vec3::new(10.0, 90.0, 0.0));
        assert_eq!(cmd.msec, 10);
    }

    #[test]
    fn the_speeds_come_from_the_cvars_and_walking_scales_them() {
        let a = actions(&["forward", "moveright", "speed"]);
        let held = Held {
            actions: Some(&a),
            mouse1: true,
            mouse2: false,
            ..Held::default()
        };
        let speeds = MoveSpeeds {
            forward: 250.0,
            side: 200.0,
            ..MoveSpeeds::default()
        };
        let cmd = build_usercmd(
            &held,
            Vec3::ZERO,
            CmdParams {
                msec: 10,
                lerp_msec: 100,
                impulse: 100,
                ..CmdParams::default()
            },
            &speeds,
        );
        assert!((cmd.forwardmove - 250.0 * 0.52).abs() < 1e-3);
        assert!((cmd.sidemove - 200.0 * 0.52).abs() < 1e-3);
        // Nothing tells the server that the player walks (`IN_RUN` is never sent).
        assert_eq!(
            cmd.buttons,
            button::ATTACK | button::FORWARD | button::MOVERIGHT
        );
        assert_eq!((cmd.impulse, cmd.lerp_msec), (100, 100));
    }

    #[test]
    fn back_uses_its_own_speed_and_swimming_has_up_and_down() {
        let a = actions(&["back", "moveup"]);
        let held = Held {
            actions: Some(&a),
            ..Held::default()
        };
        let speeds = MoveSpeeds {
            back: 300.0,
            ..MoveSpeeds::default()
        };
        let cmd = build_usercmd(&held, Vec3::ZERO, params(10), &speeds);
        assert_eq!(cmd.forwardmove, -300.0);
        assert_eq!(cmd.upmove, 320.0);
        let b = actions(&["forward", "back"]);
        let both = Held {
            actions: Some(&b),
            ..Held::default()
        };
        assert_eq!(
            build_usercmd(&both, Vec3::ZERO, params(10), &speeds).forwardmove,
            100.0
        );
    }

    /// What a server with a rifle in hand allows, and the original's own speeds.
    fn at_250() -> MoveSpeeds {
        MoveSpeeds {
            max: 250.0,
            ..MoveSpeeds::default()
        }
    }

    fn command(st: &mut InputActionState, speeds: &MoveSpeeds) -> GoldSrcUserCmd {
        let cmd = build_usercmd(&st.held(true), Vec3::ZERO, params(10), speeds);
        st.consume_impulses();
        cmd
    }

    #[test]
    fn a_key_counts_for_the_part_of_the_frame_it_was_down() {
        let speeds = MoveSpeeds::default();
        let mut st = InputActionState::default();
        let mut forward = |edges: &[bool]| {
            for &down in edges {
                st.apply_key_input("forward", down, Some(119));
            }
            let cmd = command(&mut st, &speeds);
            (cmd.forwardmove, cmd.buttons & button::FORWARD != 0)
        };
        assert_eq!(forward(&[true]), (200.0, true), "pressed in this frame");
        assert_eq!(forward(&[]), (400.0, true), "held");
        assert_eq!(forward(&[false]), (0.0, false), "let go of");
        assert_eq!(
            forward(&[true, false]),
            (100.0, false),
            "a tap has no button"
        );
        assert_eq!(forward(&[true]), (200.0, true));
        assert_eq!(
            forward(&[false, true]),
            (300.0, true),
            "let go of for a moment"
        );
        assert_eq!(forward(&[]), (400.0, true));
    }

    #[test]
    fn the_speed_limit_of_the_server_comes_before_walking() {
        let mut st = InputActionState::default();
        let hold = |st: &mut InputActionState, name: &str| {
            st.apply_action_input(name, true);
            st.consume_impulses();
        };
        hold(&mut st, "forward");
        assert_eq!(command(&mut st, &at_250()).forwardmove, 250.0);
        hold(&mut st, "speed");
        assert!((command(&mut st, &at_250()).forwardmove - 130.0).abs() < 1e-4);
        // `cl_movespeedkey` can only slow the walk down further.
        let fast = MoveSpeeds {
            walk_key: 1.0,
            ..at_250()
        };
        assert!((command(&mut st, &fast).forwardmove - 130.0).abs() < 1e-4);
        st.apply_action_input("speed", false);
        hold(&mut st, "moveright");
        let cmd = command(&mut st, &at_250());
        let each = 250.0 / 2f32.sqrt();
        assert!((cmd.forwardmove - each).abs() < 1e-3);
        assert!((cmd.sidemove - each).abs() < 1e-3);
        // The half move of the first frame stays under a limit it does not reach.
        let mut st = InputActionState::default();
        st.apply_action_input("forward", true);
        assert_eq!(command(&mut st, &at_250()).forwardmove, 200.0);
        // The mouse counts into the limit too.
        let a = actions(&["forward"]);
        let held = Held {
            actions: Some(&a),
            mouse_move: Vec3::new(0.0, 300.0, 0.0),
            ..Held::default()
        };
        let cmd = build_usercmd(&held, Vec3::ZERO, params(10), &at_250());
        assert!((cmd.forwardmove - 200.0).abs() < 1e-3 && (cmd.sidemove - 150.0).abs() < 1e-3);
    }

    #[test]
    fn either_of_two_keys_holds_an_action() {
        let speeds = MoveSpeeds::default();
        let mut st = InputActionState::default();
        let mut forward = |edges: &[(bool, Option<i32>)]| {
            for &(down, key) in edges {
                st.apply_key_input("forward", down, key);
            }
            command(&mut st, &speeds).forwardmove
        };
        assert_eq!(forward(&[(true, Some(119))]), 200.0);
        assert_eq!(forward(&[(true, Some(128))]), 400.0, "no second press");
        assert_eq!(
            forward(&[(false, Some(119))]),
            400.0,
            "the other key is down"
        );
        assert_eq!(forward(&[(false, Some(119))]), 400.0, "it was up already");
        assert_eq!(forward(&[(false, Some(128))]), 0.0);
        // Typed, without a key: `-forward` lets go of everything.
        assert_eq!(forward(&[(true, Some(119)), (true, None)]), 200.0);
        assert_eq!(forward(&[(false, None)]), 0.0);
        assert_eq!(
            forward(&[(true, None), (false, None)]),
            0.0,
            "and forgets the press"
        );
    }

    #[test]
    fn the_buttons_are_those_of_the_original() {
        let speeds = MoveSpeeds::default();
        let all = |names: &[&str]| {
            let a = actions(names);
            let held = Held {
                actions: Some(&a),
                ..Held::default()
            };
            build_usercmd(&held, Vec3::ZERO, params(10), &speeds).buttons
        };
        assert_eq!(all(&["left", "forward"]), 0x88);
        assert_eq!(all(&["right", "back"]), 0x110);
        assert_eq!(all(&["moveleft", "moveright"]), 0x600);
        assert_eq!(all(&["alt1", "reload"]), 0x6000);
        assert_eq!(all(&["showscores"]), 0x8000);
        assert_eq!(all(&["speed", "strafe", "klook", "moveup", "lookup"]), 0);
        // Dead, or the map is over.
        let score = CmdParams {
            score: true,
            ..params(10)
        };
        let cmd = build_usercmd(&Held::default(), Vec3::ZERO, score, &speeds);
        assert_eq!(cmd.buttons, 0x8000);
        // With `joystick 1` a tap of a move key has its button all the same.
        for (joystick, name, bits) in [
            (false, "forward", 0),
            (true, "forward", button::FORWARD),
            (true, "back", button::BACK),
            (true, "moveleft", 0),
        ] {
            let mut st = InputActionState::default();
            for down in [true, false] {
                st.apply_key_input(name, down, Some(1));
            }
            let p = CmdParams {
                joystick,
                ..params(10)
            };
            let cmd = build_usercmd(&st.held(true), Vec3::ZERO, p, &speeds);
            assert_eq!(cmd.buttons, bits, "{name}");
        }
        // A tap of any other button still arrives.
        let mut st = InputActionState::default();
        for down in [true, false] {
            st.apply_key_input("score", down, Some(9));
            st.apply_key_input("use", down, Some(101));
        }
        assert_eq!(command(&mut st, &speeds).buttons, 0x8020);
        assert_eq!(command(&mut st, &speeds).buttons, 0);
    }

    #[test]
    fn strafing_with_the_turn_keys_moves_and_does_not_turn() {
        let mut cam = crate::camera::Camera {
            yaw_deg: 90.0,
            pitch_deg: 0.0,
            ..Default::default()
        };
        let mut p = KeyboardLookParams {
            dt: 0.1,
            yawspeed: 210.0,
            pitchspeed: 225.0,
            anglespeedkey: 0.67,
            pitch_up: 89.0,
            pitch_down: 89.0,
        };
        let mut st = InputActionState::default();
        st.apply_action_input("right", true);
        st.apply_keyboard_angles(&mut cam, &p);
        assert!((cam.yaw_deg - (90.0 - 10.5)).abs() < 1e-4, "half a frame");
        assert_eq!(command(&mut st, &at_250()).sidemove, 0.0);
        // The turn speed counts from 50 to 250.
        for (speed, turn) in [(1000.0, 25.0), (0.0, 5.0)] {
            (cam.yaw_deg, p.yawspeed) = (90.0, speed);
            st.apply_keyboard_angles(&mut cam, &p);
            assert!((cam.yaw_deg - (90.0 - turn)).abs() < 1e-4, "{speed}");
        }
        st.apply_action_input("strafe", true);
        cam.yaw_deg = 90.0;
        st.apply_keyboard_angles(&mut cam, &p);
        assert_eq!(cam.yaw_deg, 90.0);
        let cmd = command(&mut st, &at_250());
        assert_eq!((cmd.sidemove, cmd.buttons), (250.0, button::RIGHT));
    }

    fn toks(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn unknown_commands_are_requoted_for_the_server() {
        assert_eq!(
            route_unknown(&toks(&["menuselect", "2"])),
            ConsoleRoute::Server("menuselect 2".into())
        );
        assert_eq!(
            route_unknown(&toks(&["say_team", "hello there"])),
            ConsoleRoute::Server("say_team \"hello there\"".into())
        );
    }

    #[test]
    fn cmd_and_setinfo_run_in_the_connection_and_secrets_stay_home() {
        assert_eq!(
            route_unknown(&toks(&["cmd", "jointeam 2"])),
            ConsoleRoute::Local("cmd \"jointeam 2\"".into())
        );
        assert_eq!(
            route_unknown(&toks(&["setinfo", "model", "gign"])),
            ConsoleRoute::Local("setinfo model gign".into())
        );
        for name in [
            "rcon_password",
            "RCON",
            "password",
            "sv_password",
            "exec",
            "bind",
        ] {
            assert_eq!(
                route_unknown(&toks(&[name, "x"])),
                ConsoleRoute::Denied,
                "{name}"
            );
        }
        assert_eq!(route_unknown(&[]), ConsoleRoute::Denied);
    }

    #[test]
    fn frame_times_carry_their_remainder() {
        let mut c = CmdClock::default();
        // Sub-millisecond frames return 0 ms and bank remainder until >= 1 ms.
        assert_eq!(c.msec(0.0006), 0);
        assert_eq!(c.msec(0.0006), 1);
        let mut c2 = CmdClock::default();
        // 6.9 ms frames: the sent milliseconds add up to the real time, within one ms.
        let total: u32 = (0..1000).map(|_| u32::from(c2.msec(0.0069))).sum();
        assert!((6899..=6900).contains(&total), "{total}");
        // Frames up to 255 ms preserve sub-ms carry; hitches > 255 ms clamp to 255 and drop excess.
        let mut c3 = CmdClock::default();
        assert_eq!(c3.msec(0.0008), 0);
        assert_eq!(c3.msec(0.25), 250);
        assert_eq!(c3.msec(0.0005), 1);
        assert_eq!(c3.msec(0.5), 255);
        assert_eq!(c3.msec(0.0005), 0);
        assert_eq!(c3.msec(-0.1), 0);
        assert_eq!(c3.msec(f64::NAN), 0);
    }

    #[test]
    fn msec_histogram_matches_retail_at_the_filter_rates() {
        // `1/100.5 s` frames: 10 ms with a 9 every 20th. 60 Hz vsync: 16, 17, 17.
        let histogram = |dt: f64| {
            let mut c = CmdClock::default();
            let mut h = BTreeMap::new();
            for _ in 0..2000 {
                *h.entry(c.msec(dt)).or_insert(0u32) += 1;
            }
            h
        };
        assert_eq!(
            histogram(1.0 / 100.5),
            BTreeMap::from([(9, 100), (10, 1900)])
        );
        assert_eq!(
            histogram(1.0 / 60.0),
            BTreeMap::from([(16, 667), (17, 1333)])
        );
    }

    #[test]
    fn frame_pacer_never_releases_early_and_never_ends_on_a_sleep() {
        let t0 = Instant::now();
        let at = |us: u64| t0 + Duration::from_micros(us);
        let target = FramePacer::target(100.0, 1.0);
        let mut p = FramePacer::new(t0);

        // Far from the deadline it may sleep, but only until `SLEEP_MARGIN` before it.
        assert_eq!(
            p.poll(at(1000), target),
            Pace::SleepUntil(t0 + target - FramePacer::SLEEP_MARGIN)
        );
        // Inside the margin it only polls.
        assert_eq!(p.poll(at(7951), target), Pace::Poll);
        assert_eq!(p.poll(at(9950), target), Pace::Poll);
        assert_eq!(p.poll(at(9951), target), Pace::Run);
        // The next frame is measured from the release, not from the missed deadline.
        assert_eq!(p.poll(at(9951 + 9950), target), Pace::Poll);
        assert_eq!(p.poll(at(9951 + 9951), target), Pace::Run);
        // A late frame is not made up.
        assert_eq!(p.poll(at(100_000), target), Pace::Run);
        assert_eq!(p.poll(at(109_950), target), Pace::Poll);
        assert_eq!(p.poll(at(109_951), target), Pace::Run);
    }

    #[test]
    fn frame_pacer_target_scales_with_host_timescale() {
        assert_eq!(
            FramePacer::target(100.0, 1.0),
            Duration::from_nanos(9_950_249)
        );
        assert_eq!(
            FramePacer::target(100.0, 2.0),
            Duration::from_nanos(19_900_498)
        );
        assert_eq!(FramePacer::target(0.5, 1.0), Duration::from_secs(1));
    }

    #[test]
    fn non_finite_inputs_do_not_panic_or_leak_to_usercmd() {
        let mut c = CmdClock::default();
        assert_eq!(c.lerp_msec(0.1, -0.05), 100);
        assert_eq!(c.lerp_msec(f32::NAN, f32::NAN), 100);

        let mut actions = HashSet::new();
        actions.insert("forward".into());
        let held = Held {
            actions: Some(&actions),
            ..Default::default()
        };
        let cmd = build_usercmd(
            &held,
            Vec3::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
            CmdParams::default(),
            &MoveSpeeds {
                forward: f32::NAN,
                back: f32::INFINITY,
                side: f32::NAN,
                up: f32::NEG_INFINITY,
                walk_key: f32::NAN,
                max: f32::NAN,
            },
        );
        assert!(cmd.viewangles.is_finite());
        assert!(cmd.forwardmove.is_finite() && cmd.sidemove.is_finite() && cmd.upmove.is_finite());
    }

    #[test]
    fn the_interpolation_amount_drifts_to_ex_interp() {
        // The first command already announces the default 100 ms.
        let mut c = CmdClock::default();
        assert_eq!(c.lerp_msec(0.1, 0.01), 100);
        // At most 0.5 ms per 10 ms frame; a started millisecond is cut off.
        assert_eq!(c.lerp_msec(0.05, 0.01), 99);
        assert_eq!(c.lerp_msec(0.05, 0.01), 99);
        assert_eq!(c.lerp_msec(0.05, 0.01), 98);
        for _ in 0..200 {
            c.lerp_msec(0.05, 0.01);
        }
        assert_eq!(c.lerp_msec(0.05, 0.01), 50);
        // A new connection keeps the amount.
        c.msec(0.0005);
        c.restart();
        assert_eq!(c.lerp_msec(0.05, 0.01), 50);
        assert_eq!(c.msec(0.0006), 0, "the carried time is gone");
        // The value stays in 0..=100.
        for _ in 0..100_000 {
            c.lerp_msec(5.0, 0.01);
        }
        assert_eq!(c.lerp_msec(5.0, 0.01), 100);
    }

    #[test]
    fn every_whole_interpolation_amount_is_announced_exactly() {
        let mut c = CmdClock::default();
        for ms in 0..=100u8 {
            assert_eq!(
                c.lerp_msec(f32::from(ms) / 1000.0, 100.0),
                i16::from(ms),
                "a goal reached is not one millisecond short"
            );
        }
        // `cl_updaterate 60`: the lower bound 1000 / 60 is cut to 16.
        assert_eq!(c.lerp_msec(1.0 / 60.0, 100.0), 16);
    }

    #[test]
    fn mwheelup_plus_jump_latches_frame_n_and_clears_frame_n_plus_1() {
        let mut reg = cs_cvar::CVarRegistry::new_with_defaults();
        reg.bind("mwheelup", "+jump");

        let mut state = InputActionState::default();
        let dispatch_notch = |reg: &mut cs_cvar::CVarRegistry, state: &mut InputActionState| {
            for pressed in [true, false] {
                for act in reg.handle_key_bind("mwheelup", pressed) {
                    if let cs_cvar::EngineAction::ActionInput { name, pressed, key } = act {
                        state.apply_key_input(name, pressed, key);
                    }
                }
            }
        };

        // Single wheel-up notch within frame N (press + release before build_usercmd).
        assert_eq!(state.accumulate_wheel(1.0, true), 1);
        dispatch_notch(&mut reg, &mut state);
        assert!(
            !state.active_actions.contains("jump"),
            "release already cleared held state"
        );

        let cmd_n = build_usercmd(
            &state.held(true),
            Vec3::ZERO,
            params(10),
            &MoveSpeeds::default(),
        );
        state.consume_impulses();
        assert_ne!(cmd_n.buttons & button::JUMP, 0, "frame N must emit JUMP");

        // Frame N+1 with no wheel input must clear JUMP.
        let cmd_n1 = build_usercmd(
            &state.held(true),
            Vec3::ZERO,
            params(10),
            &MoveSpeeds::default(),
        );
        state.consume_impulses();
        assert_eq!(
            cmd_n1.buttons & button::JUMP,
            0,
            "frame N+1 must clear JUMP"
        );

        // Accumulated 120px PixelDelta produces a fresh JUMP edge on frame N+2 (1 -> 0 -> 1).
        assert_eq!(state.accumulate_wheel(60.0, false), 0);
        assert_eq!(state.accumulate_wheel(60.0, false), 1);
        dispatch_notch(&mut reg, &mut state);
        let cmd_n2 = build_usercmd(
            &state.held(true),
            Vec3::ZERO,
            params(10),
            &MoveSpeeds::default(),
        );
        state.consume_impulses();
        assert_ne!(
            cmd_n2.buttons & button::JUMP,
            0,
            "frame N+2 must re-trigger JUMP"
        );
    }

    #[test]
    fn mouse4_bound_to_voicerecord_toggles_action() {
        let mut reg = cs_cvar::CVarRegistry::new_with_defaults();
        reg.bind("mouse4", "+voicerecord");
        let mut state = InputActionState::default();

        for act in reg.handle_key_bind("mouse4", true) {
            if let cs_cvar::EngineAction::ActionInput { name, pressed, key } = act {
                state.apply_key_input(name, pressed, key);
            }
        }
        assert!(state.active_actions.contains("voicerecord"));

        for act in reg.handle_key_bind("mouse4", false) {
            if let cs_cvar::EngineAction::ActionInput { name, pressed, key } = act {
                state.apply_key_input(name, pressed, key);
            }
        }
        assert!(!state.active_actions.contains("voicerecord"));
    }

    #[test]
    fn the_wheel_is_bound_to_invprev_and_invnext() {
        let mut reg = cs_cvar::CVarRegistry::new_with_defaults();
        assert_eq!(
            reg.handle_key_bind("mwheelup", true),
            vec![cs_cvar::EngineAction::InvPrev]
        );
        assert_eq!(
            reg.handle_key_bind("mwheeldown", true),
            vec![cs_cvar::EngineAction::InvNext]
        );
    }

    #[test]
    fn keyboard_turn_lookup_strafe_and_klook_angles() {
        let mut cam = crate::camera::Camera {
            yaw_deg: 90.0,
            pitch_deg: 0.0,
            ..Default::default()
        };

        let mut st = InputActionState::default();
        let hold = |st: &mut InputActionState, name: &str| {
            st.apply_action_input(name, true);
            st.consume_impulses();
        };
        hold(&mut st, "left");
        let p = KeyboardLookParams {
            dt: 0.5,
            yawspeed: 210.0,
            pitchspeed: 225.0,
            anglespeedkey: 0.67,
            pitch_up: 89.0,
            pitch_down: 89.0,
        };
        st.apply_keyboard_angles(&mut cam, &p);
        assert!((cam.yaw_deg - 195.0).abs() < 1e-4);

        hold(&mut st, "speed");
        st.apply_keyboard_angles(&mut cam, &p);
        assert!((cam.yaw_deg - (195.0 + 210.0 * 0.67 * 0.5)).abs() < 1e-3);
        st.apply_action_input("left", false);
        st.apply_action_input("speed", false);
        st.consume_impulses();

        hold(&mut st, "lookup");
        st.apply_keyboard_angles(&mut cam, &p);
        assert!((cam.pitch_deg - (-112.5_f32).clamp(-89.0, 89.0)).abs() < 1e-4);
        st.apply_action_input("lookup", false);
        st.consume_impulses();

        // +klook converts +forward/+back into pitch and zeros usercmd forwardmove.
        cam.pitch_deg = 0.0;
        hold(&mut st, "klook");
        hold(&mut st, "forward");
        hold(&mut st, "moveup");
        st.apply_keyboard_angles(&mut cam, &p);
        assert!(cam.pitch_deg < -80.0);
        let cmd = build_usercmd(
            &st.held(true),
            Vec3::new(cam.pitch_deg, cam.yaw_deg, 0.0),
            CmdParams::default(),
            &MoveSpeeds::default(),
        );
        assert_eq!(cmd.forwardmove, 0.0);
        assert_eq!(cmd.upmove, 320.0);
    }

    /// The commands of a picture of `dt` seconds, as distances from its start.
    fn even_commands(clock: &mut CmdClock, dt: f64) -> Vec<f64> {
        let mut at = 0.0;
        let mut times = Vec::new();
        while let Some(step) = clock.next_even(dt - at, true) {
            at += step;
            times.push(at);
        }
        clock.pass_even(dt - at);
        times
    }

    #[test]
    fn the_even_clock_makes_a_hundred_commands_a_second_at_any_frame_rate() {
        for fps in [30, 60, 72, 100, 144, 165, 240, 360, 1000] {
            let mut clock = CmdClock::default();
            let dt = 1.0 / f64::from(fps);
            let (mut made, mut last) = (0, 0.0);
            for picture in 0..10 * fps {
                let start = f64::from(picture) * dt;
                for at in even_commands(&mut clock, dt) {
                    let at = start + at;
                    assert!((at - last - 0.01).abs() < 1e-6, "{fps} fps: {last} {at}");
                    last = at;
                    made += 1;
                }
                let since = start + dt - last;
                assert!(
                    (clock.even_share() * 0.01 - since).abs() < 1e-6,
                    "{fps} fps"
                );
            }
            assert_eq!(made, 1000, "{fps} fps");
        }
    }

    #[test]
    fn a_command_at_the_very_moment_of_an_input_has_it() {
        let mut clock = CmdClock::default();
        assert_eq!(clock.next_even(0.0099, false), None);
        assert_eq!(clock.next_even(0.01, false), None);
        assert_eq!(clock.next_even(0.01, true), Some(0.01));
        clock.pass_even(0.004);
        assert!((clock.even_share() - 0.4).abs() < 1e-9);
        let step = clock.next_even(0.0061, false).expect("it is over");
        assert!((step - 0.006).abs() < 1e-9);
        assert_eq!(clock.even_share(), 0.0);
    }

    #[test]
    fn only_a_wish_limits_the_frame_rate_of_the_even_clock() {
        for (fps_max, over, slots, limit) in [
            (100.0, false, 32, None),
            (100.0, true, 32, Some(100.0)),
            (60.0, false, 32, Some(60.0)),
            (60.0, true, 1, Some(60.0)),
            (300.0, false, 32, Some(300.0)),
            (300.0, true, 32, Some(300.0)),
            (99.0, false, 32, Some(99.0)),
            (0.0, false, 32, None),
            (0.0, true, 1, None),
            (5.0, false, 32, Some(20.0)),
            (5.0, false, 1, Some(5.0)),
            (f32::NAN, false, 32, None),
        ] {
            let got = even_clock_fps_limit(fps_max, over, slots);
            assert_eq!(got, limit, "fps_max {fps_max} fps_override {over}");
        }
        // Without a limit no picture is so short that the game's time runs ahead.
        for timescale in [0.05, 1.0, 10.0] {
            let shortest = FramePacer::no_limit(timescale);
            let counted = frame_seconds(shortest, timescale);
            let passed = shortest.as_secs_f64() * f64::from(timescale);
            assert!((counted - passed).abs() < 1e-7, "{timescale}");
        }
    }
}
