//! The even clock of the commands (`cl_cmd_100hz 1`): the same movement at any frame rate.
//!
//! The original makes one command a picture, as long as the picture, so its movement depends on the
//! frame rate, and everybody plays at 100. Here a clock makes a command every 10 ms, and with each
//! runs the whole frame of a client at exactly 100 frames a second: the view turns by the mouse
//! and the keys of these 10 ms, the command is predicted and sent, and a local server answers it.
//! The pictures come as they like. One between two commands shows the way to the next: the
//! movement tries the next command out with the present input, and the view is as far on the way
//! to it as its time has passed.
//!
//! Below 100 pictures a second several commands fall into one picture. Each is made from what was
//! held at its own time: before an input counts, the commands that were due get what was held until
//! then ([`Cs16App::input_comes`]). While a picture is drawn no event is handled. They come all at
//! once after it, and the way of the mouse in them is spread over the time.

#[cfg(test)]
mod tests;

use super::*;
use cs_client::input::{EVEN_CMD_MSEC, EVEN_CMD_SECS};
use cs_local::MAX_FRAME_SECS;

/// What the even clock keeps between the pictures.
#[derive(Debug, Default)]
pub(super) struct EvenClock {
    /// Seconds of the coming picture whose commands are made.
    made: f64,
    /// Events are handled when they happen. While a picture is drawn they wait, and then come all
    /// at once; they count from the start of the next picture, as in the original.
    pub live: bool,
    /// They were, up to this picture: the client had to wait for it.
    pub waited: bool,
    /// Commands since the last picture, and how many this picture has.
    commands: u32,
    in_picture: u32,
    /// Seconds of the pictures of a demo that no effect has counted yet.
    uncounted: f64,
    look: Look,
    /// The time of the events of a test, and what every command of it left.
    #[cfg(test)]
    now: Option<Instant>,
    #[cfg(test)]
    way: Vec<tests::Step>,
    /// A test draws without the look ahead.
    #[cfg(test)]
    pub blind: bool,
}

/// The view between two commands. Each picture turns it anew from where the last command left it, so
/// the next command turns it by the sum of its 10 ms, however many pictures those had.
#[derive(Debug, Default)]
struct Look {
    /// Pitch and yaw after the last command, or as something else than the player set them since.
    from: Option<[f32; 2]>,
    /// Seconds after the last command at which `from` was so.
    from_at: f64,
    /// The way of the mouse since then, and whether it could turn the view.
    mouse: (f64, f64),
    turned: bool,
    /// What the last picture showed, and when.
    shown: [f32; 2],
    shown_at: f64,
}

impl EvenClock {
    pub(super) fn no_command_in_last_picture(&self) -> bool {
        self.in_picture == 0
    }
}

impl Cs16App {
    /// The commands come from the even clock. A demo's free camera has nobody to agree with: it
    /// flies with the pictures.
    pub(super) fn has_even_clock(&self) -> bool {
        self.session.in_game() && !self.session.is_demo() && self.cvars.get_bool("cl_cmd_100hz")
    }

    /// Every frame is a command again.
    pub(super) fn stop_even_clock(&mut self) {
        self.cmd_clock.stop_even();
        self.even.made = 0.0;
        self.even.look = Look::default();
    }

    /// An input is about to count: the commands that were due before it are made first. `true` when
    /// one of them ended the game.
    pub(super) fn input_comes(&mut self, event_loop: Option<&ActiveEventLoop>) -> bool {
        if !self.even.live || !self.has_even_clock() {
            return false;
        }
        let passed = self
            .event_time()
            .saturating_duration_since(self.last_frame)
            .as_secs_f64();
        let passed = (passed * f64::from(self.timescale())).min(MAX_FRAME_SECS);
        // With frames of a set length the events have no time in them.
        if passed < self.even.made + self.cmd_clock.even_wait()
            || self.headless_fixed_dt.is_some()
            || self.fixed_frame_seconds().is_some()
        {
            return false;
        }
        self.run_commands(passed, false, false, event_loop)
    }

    /// Every batch of events is handled, and the next picture comes at `pace`. `true` when a
    /// command ended the game.
    pub(super) fn events_handled(
        &mut self,
        pace: Pace,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        if pace == Pace::Run {
            self.even.waited |= std::mem::take(&mut self.even.live);
            return false;
        }
        // What came while the last picture was drawn is handled: from now on an event is handled
        // when it happens.
        let first = !std::mem::replace(&mut self.even.live, true);
        if !self.has_even_clock() {
            return false;
        }
        if !first {
            // The cursor went its way just now, after the commands that are due.
            let ended = self.input_comes(event_loop);
            self.read_cursor(CursorLook::take_motion);
            return ended;
        }
        self.read_cursor(CursorLook::take_motion);
        let now = self.event_time();
        let passed = now.saturating_duration_since(self.last_frame);
        let passed = passed.as_secs_f64() * f64::from(self.timescale());
        if self.headless_fixed_dt.is_some() || self.fixed_frame_seconds().is_some() {
            return false;
        }
        self.run_commands(passed.min(MAX_FRAME_SECS), false, true, event_loop)
    }

    fn event_time(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = self.even.now {
            return now;
        }
        Instant::now()
    }

    /// The commands of the coming picture up to `until` seconds from the last one, each with a frame
    /// of its own; one that is due at that very moment only with `to_end`. With `at_once` the way of
    /// the mouse came in one piece for all the time up to `until`.
    fn run_commands(
        &mut self,
        until: f64,
        to_end: bool,
        at_once: bool,
        event_loop: Option<&ActiveEventLoop>,
    ) -> bool {
        while self.has_even_clock()
            && let Some(step) = self.cmd_clock.next_even(until - self.even.made, to_end)
        {
            let left = until - self.even.made;
            self.even.made += step;
            self.even.commands += 1;
            // Every command has the part of its time.
            let part = if at_once && step < left {
                step / left
            } else {
                1.0
            };
            let waited = self.cvars.tick_wait_queue();
            if !waited.is_empty() && self.process_actions(waited, event_loop) {
                return true;
            }
            let (dx, dy) = self.pending_mouse_delta;
            self.pending_mouse_delta = (dx * part, dy * part);
            self.turn_view(EVEN_CMD_SECS, true);
            if part < 1.0 && !self.hud_intermission() {
                let (dx, dy) = (dx * (1.0 - part), dy * (1.0 - part));
                self.accumulate_raw_mouse_delta(dx, dy);
            }
            self.think_weapon_menu();
            self.queue_command(EVEN_CMD_MSEC, EVEN_CMD_SECS as f32);
            self.session.advance_command(step);
            self.apply_view_angle_updates();
            #[cfg(test)]
            self.note_step();
        }
        false
    }

    /// A picture `dt` seconds after the last one: the commands that are still due, then the session
    /// and the view at the time of the picture.
    pub(super) fn advance_evenly(&mut self, dt: f64, event_loop: Option<&ActiveEventLoop>) -> bool {
        let waited = std::mem::take(&mut self.even.waited);
        if self.run_commands(dt, true, !waited, event_loop) {
            return true;
        }
        self.even.in_picture = std::mem::take(&mut self.even.commands);
        let rest = (dt - std::mem::take(&mut self.even.made)).max(0.0);
        self.cmd_clock.pass_even(rest);
        self.session.advance_picture(rest);
        self.turn_view(self.cmd_clock.even_share() * EVEN_CMD_SECS, false);
        false
    }

    /// Turns the view to `at` seconds after the last command: by the keys and the mouse since then.
    /// With the next command (`command`) that is what the view goes on from.
    fn turn_view(&mut self, at: f64, command: bool) {
        let now = [self.camera.pitch_deg, self.camera.yaw_deg];
        let look = &mut self.even.look;
        let from = match look.from {
            Some(from) if look.shown == now => from,
            // The server turned it, or a menu, or it is the first time.
            _ => {
                (look.from_at, look.mouse, look.turned) = (look.shown_at, (0.0, 0.0), false);
                *look.from.insert(now)
            }
        };
        [self.camera.pitch_deg, self.camera.yaw_deg] = from;
        self.mouse_move = Vec3::ZERO;
        let mut raw = (0.0, 0.0);
        if self.hud_intermission() {
            // As in `render_and_step`: the motion is dropped.
            self.pending_mouse_delta = (0.0, 0.0);
            self.prev_mouse_delta = (0.0, 0.0);
        } else {
            self.turn_by_keys((at - self.even.look.from_at) as f32);
            let takes = self.wants_mouse_capture();
            let look = &mut self.even.look;
            if takes {
                let (dx, dy) = std::mem::take(&mut self.pending_mouse_delta);
                look.mouse = (look.mouse.0 + dx, look.mouse.1 + dy);
                look.turned = true;
            }
            // Also when a menu opened since: the way before it was shown already.
            if look.turned {
                raw = (look.mouse.0 as f32, look.mouse.1 as f32);
                let before = if command { 1.0 } else { at / EVEN_CMD_SECS };
                self.turn_by_mouse(raw, before as f32);
            }
        }
        let shown = [self.camera.pitch_deg, self.camera.yaw_deg];
        let look = &mut self.even.look;
        (look.shown, look.shown_at) = (shown, at);
        if command {
            self.prev_mouse_delta = raw;
            *look = Look {
                from: Some(shown),
                shown,
                ..Look::default()
            };
        }
    }

    /// The view of a picture between two commands: see [`cs_clientcore::Connection::look_ahead`].
    pub(super) fn look_ahead(&mut self) {
        #[cfg(test)]
        if self.even.blind {
            return;
        }
        let share = self.cmd_clock.even_share();
        // At the very time of a command the prediction has just run.
        if !self.has_even_clock() || share < 1e-4 {
            return;
        }
        let alive_angles = self.alive_angles;
        let next = self.present_command(CmdParams {
            msec: EVEN_CMD_MSEC,
            ..CmdParams::default()
        });
        self.alive_angles = alive_angles;
        self.session.look_ahead(&next, share as f32);
    }

    /// Some effects of the original take one step in every picture: a smoke cloud thins out, the
    /// crosshair closes, the icon of the bomb goes dark. At 1000 pictures a second they would be
    /// over ten times as fast. With the even clock they take the steps a client at 100 frames a
    /// second takes in the time.
    pub(super) fn count_effect_steps(&mut self, dt: f64) {
        let steps = if !self.cvars.get_bool("cl_cmd_100hz") {
            1
        } else if self.has_even_clock() {
            self.even.in_picture
        } else {
            let passed = self.even.uncounted + dt;
            let steps = (passed / EVEN_CMD_SECS + 1e-6).floor();
            self.even.uncounted = (passed - steps * EVEN_CMD_SECS).max(0.0);
            steps as u32
        };
        self.session.view.effect_steps = steps;
        self.crosshair_state.steps = steps;
        self.hud_anim.steps = Some(steps);
    }

    /// The time `cl_ljstats` has something new to look at in this picture for.
    pub(super) fn ljstats_seconds(&self, dt: f32) -> Option<f32> {
        if !self.has_even_clock() {
            return Some(dt);
        }
        let commands = self.even.in_picture;
        (commands > 0).then_some(commands as f32 * EVEN_CMD_SECS as f32)
    }
}
