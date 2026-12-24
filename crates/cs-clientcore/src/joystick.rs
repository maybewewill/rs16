//! The game controller of the client (client.dll: `IN_Commands` `0x10035510`, `IN_JoyMove`
//! `0x10035ae0`, `Joy_AdvancedUpdate` `0x100365b0`), as arithmetic only. Nothing here reads a
//! device: the client has no crate for that.

use cs_cvar::CVarRegistry;

/// The buttons of an SDL game controller the client asks for.
pub const BUTTONS: usize = 21;

/// What an axis moves (`joyadvaxis*` & 0xF).
const FORWARD: u32 = 1;
const LOOK: u32 = 2;
const SIDE: u32 = 3;
const TURN: u32 = 4;
/// `joyadvaxis*` & 0x10: the axis turns by itself, not by the keyboard's speed and the frame time.
const RELATIVE: u32 = 0x10;

const AXIS_CVARS: [&str; 6] = [
    "joyadvaxisx",
    "joyadvaxisy",
    "joyadvaxisz",
    "joyadvaxisr",
    "joyadvaxisu",
    "joyadvaxisv",
];

/// The key a button presses: `JOY1`..`JOY4`, then `AUX5`..`AUX21`.
pub fn button_key(button: usize) -> Option<String> {
    match button {
        0..4 => Some(format!("JOY{}", button + 1)),
        4..BUTTONS => Some(format!("AUX{}", button + 1)),
        _ => None,
    }
}

/// The six axes of the client, from the first four of an SDL game controller: the left stick,
/// the right stick. The slots left over read the first axis again.
pub fn slots(sdl: [i16; 4]) -> [i16; 6] {
    [sdl[0], sdl[1], sdl[2], sdl[3], sdl[0], sdl[0]]
}

/// What each slot moves. Without `joyadvanced` the first turns and the second walks.
pub fn axis_map(cvars: &CVarRegistry) -> [u32; 6] {
    if cvars.get_f32("joyadvanced") == 0.0 {
        return [TURN, FORWARD, 0, 0, 0, 0];
    }
    AXIS_CVARS.map(|name| (cvars.get_f32(name) as i64 & i64::from(0xF | RELATIVE)) as u32)
}

/// The keys of the keyboard that change what an axis does.
#[derive(Debug, Clone, Copy, Default)]
pub struct Held {
    pub speed: bool,
    pub jlook: bool,
    pub strafe: bool,
}

/// What one frame of the controller does: the view after it, the moves to add to the command and
/// whether the pitch stops drifting back.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct JoyMove {
    pub pitch: f32,
    pub yaw: f32,
    pub forward: f32,
    pub side: f32,
    pub stop_drift: bool,
}

/// `IN_JoyMove`: `axes` as [`slots`] gives them. Does nothing with `joystick 0`.
pub fn joy_move(
    cvars: &CVarRegistry,
    axes: [i16; 6],
    held: Held,
    (pitch, yaw): (f32, f32),
    frametime: f32,
) -> JoyMove {
    let mut out = JoyMove {
        pitch,
        yaw,
        ..JoyMove::default()
    };
    let c = |name: &str| cvars.get_f32(name);
    if c("joystick") == 0.0 {
        return out;
    }
    let advanced = c("joyadvanced") != 0.0;
    let speed = if held.speed {
        c("cl_movespeedkey")
    } else {
        1.0
    };
    let aspeed = speed * frametime;
    for (raw, control) in axes.into_iter().zip(axis_map(cvars)) {
        let mut v = f32::from(raw);
        if c("joywwhack2") != 0.0 && control & 0xF == TURN {
            let curved = (f64::from(v.abs()) / 800.0).powf(1.3) * 300.0;
            let curved = curved.min(14000.0) as f32;
            v = if v > 0.0 { curved } else { -curved };
        }
        v /= 32768.0;
        let relative = control & RELATIVE != 0;
        // A turn by the stick: by the keyboard's speed, or 180 degrees of its own.
        let turn = |sensitivity: f32, rate: &str| {
            if relative {
                v * sensitivity * speed * 180.0
            } else {
                v * sensitivity * aspeed * c(rate)
            }
        };
        match control & 0xF {
            FORWARD if !advanced && held.jlook => {
                if v.abs() > c("joypitchthreshold") {
                    let d = v * c("joypitchsensitivity") * aspeed * c("cl_pitchspeed");
                    out.pitch += if c("m_pitch") < 0.0 { -d } else { d };
                    out.stop_drift = true;
                } else {
                    out.stop_drift |= c("lookspring") == 0.0;
                }
            }
            FORWARD if v.abs() > c("joyforwardthreshold") => {
                out.forward += v * c("joyforwardsensitivity") * speed * c("cl_forwardspeed");
            }
            SIDE if v.abs() > c("joysidethreshold") => {
                out.side += v * c("joysidesensitivity") * speed * c("cl_sidespeed");
            }
            TURN if held.strafe || (c("lookstrafe") != 0.0 && held.jlook) => {
                if v.abs() > c("joysidethreshold") {
                    out.side -= v * c("joysidesensitivity") * speed * c("cl_sidespeed");
                }
            }
            TURN if v.abs() > c("joyyawthreshold") => {
                out.yaw += turn(c("joyyawsensitivity"), "cl_yawspeed");
            }
            LOOK if held.jlook => {
                if v.abs() > c("joypitchthreshold") {
                    out.pitch += turn(c("joypitchsensitivity"), "cl_pitchspeed");
                    out.stop_drift = true;
                } else {
                    out.stop_drift |= c("lookspring") == 0.0;
                }
            }
            _ => {}
        }
    }
    out.pitch = out.pitch.min(c("cl_pitchdown")).max(-c("cl_pitchup"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cvars(set: &[(&str, &str)]) -> CVarRegistry {
        let mut c = CVarRegistry::new_with_defaults();
        c.set("joystick", "1");
        for (name, value) in set {
            c.set(name, *value);
        }
        c
    }

    fn run(c: &CVarRegistry, axes: [i16; 6], held: Held) -> JoyMove {
        joy_move(c, axes, held, (0.0, 0.0), 0.1)
    }

    const HALF: i16 = 16384;

    #[test]
    fn buttons_are_joy_and_aux_keys() {
        assert_eq!(button_key(0).as_deref(), Some("JOY1"));
        assert_eq!(button_key(3).as_deref(), Some("JOY4"));
        assert_eq!(button_key(4).as_deref(), Some("AUX5"));
        assert_eq!(button_key(20).as_deref(), Some("AUX21"));
        assert_eq!(button_key(21), None);
    }

    #[test]
    fn the_left_stick_turns_and_walks_by_default() {
        let c = cvars(&[]);
        let axes = slots([HALF, -HALF, HALF, HALF]);
        let out = run(&c, axes, Held::default());
        // yaw: 0.5 * -1 * 0.1 s * 210; forward: -0.5 * -1 * 400.
        assert_eq!((out.yaw, out.forward, out.side), (-10.5, 200.0, 0.0));
        assert_eq!(out.pitch, 0.0);
        let walk = Held {
            speed: true,
            ..Held::default()
        };
        assert_eq!(run(&c, axes, walk).forward, 200.0 * 0.52);
        let off = cvars(&[("joystick", "0")]);
        assert_eq!(run(&off, axes, Held::default()), JoyMove::default());
    }

    #[test]
    fn an_axis_within_its_threshold_does_nothing() {
        let c = cvars(&[]);
        // 4915 / 32768 is just below 0.15.
        let out = run(&c, slots([4915, 4915, 0, 0]), Held::default());
        assert_eq!(out, JoyMove::default());
        // The same for the view up and down and for the steps aside.
        let held = Held {
            jlook: true,
            strafe: true,
            ..Held::default()
        };
        let out = run(&c, slots([4915, 4915, 0, 0]), held);
        assert_eq!((out.pitch, out.side), (0.0, 0.0));
    }

    #[test]
    fn jlook_and_strafe_change_what_the_stick_does() {
        let c = cvars(&[]);
        let held = Held {
            jlook: true,
            strafe: true,
            ..Held::default()
        };
        let out = run(&c, slots([HALF, HALF, 0, 0]), held);
        // pitch: 0.5 * 1 * 0.1 s * 225; side: -(0.5 * -1 * 400); no walking.
        assert_eq!((out.pitch, out.side, out.forward), (11.25, 200.0, 0.0));
        assert_eq!(out.yaw, 0.0);
        assert!(out.stop_drift);
        let inverted = cvars(&[("m_pitch", "-0.022")]);
        assert_eq!(run(&inverted, slots([0, HALF, 0, 0]), held).pitch, -11.25);
        // The view stops at `cl_pitchdown`.
        let far = joy_move(&c, slots([0, HALF, 0, 0]), held, (85.0, 0.0), 0.1);
        assert_eq!(far.pitch, 89.0);
    }

    #[test]
    fn the_advanced_map_and_the_relative_flag() {
        let c = cvars(&[
            ("joyadvanced", "1"),
            ("joyadvaxisz", "3"),
            // Turn (4) + relative (16).
            ("joyadvaxisr", "20"),
        ]);
        assert_eq!(axis_map(&c), [0, 0, 3, 20, 0, 0]);
        let out = run(&c, slots([HALF, HALF, HALF, HALF]), Held::default());
        // side: 0.5 * -1 * 400; yaw: 0.5 * -1 * 180, whatever the frame took.
        assert_eq!((out.side, out.yaw, out.forward), (-200.0, -90.0, 0.0));
    }

    #[test]
    fn joywwhack2_curves_the_turn() {
        let c = cvars(&[("joywwhack2", "1")]);
        // (8000 / 800) ^ 1.3 * 300 of 32768.
        let curved = (10.0_f64.powf(1.3) * 300.0) as f32 / 32768.0;
        for (raw, v) in [(8000, curved), (-8000, -curved), (HALF, 14000.0 / 32768.0)] {
            let out = run(&c, slots([raw, 0, 0, 0]), Held::default());
            assert!((out.yaw - -v * 0.1 * 210.0).abs() < 1e-4, "{}", out.yaw);
        }
    }
}
