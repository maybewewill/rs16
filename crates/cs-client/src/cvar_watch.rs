//! What the HUD of the original puts back while it draws.
//!
//! `CHud::Redraw` of retail `client.dll` (`0x10053e80`) looks at a few cvars twice a second. Some
//! it only sets again; a changed view limit, light gamma or model light also ends the game with
//! `kill`, and the view limits with `disconnect`. A sensitivity that jumps by more than 0.2
//! within two seconds of the last change goes back to what it was.

use cs_cvar::CVarRegistry;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CvarWatch {
    /// The sensitivity that counts as the player's own; negative before the first look.
    sensitivity: f32,
    /// Until when a jump of the sensitivity is taken back.
    guarded_until: f64,
    next_look: Option<f64>,
}

impl Default for CvarWatch {
    fn default() -> Self {
        Self {
            sensitivity: -1.0,
            guarded_until: 0.0,
            next_look: None,
        }
    }
}

impl CvarWatch {
    /// `CHud::VidInit`: a new map is looked at at once.
    pub fn new_map(&mut self) {
        self.next_look = None;
    }

    /// The console lines to run now, in order.
    pub fn check(&mut self, now: f64, night_vision: bool, cvars: &CVarRegistry) -> Vec<String> {
        if self.next_look.is_some_and(|next| now <= next) {
            return Vec::new();
        }
        self.next_look = Some(now + 0.5);
        let mut lines = Vec::new();
        let mut say = |line: &str| lines.push(line.to_string());
        if cvars.get_f32("r_drawviewmodel") != 1.0 {
            say("r_drawviewmodel 1");
        }
        for name in ["cl_pitchup", "cl_pitchdown"] {
            if cvars.get_f32(name) != 89.0 {
                say(&format!("{name} 89"));
                say("kill");
                say("disconnect");
            }
        }

        let typed = cvars.get_f32("sensitivity");
        if self.sensitivity < 0.0 {
            self.sensitivity = typed;
        }
        if typed < 0.2 {
            say("sensitivity 1");
        } else if self.guarded_until > now && (typed - self.sensitivity).abs() > 0.2 {
            say(&format!("sensitivity {:.2}", self.sensitivity));
            self.guarded_until = now + 2.0;
        }
        if self.sensitivity != typed && now > self.guarded_until {
            self.sensitivity = typed;
            self.guarded_until = now + 2.0;
        }

        if !night_vision {
            if cvars.get_f32("lightgamma") != 2.5 {
                say("lightgamma 2.500000");
                say("kill");
            }
            if cvars.get_f32("direct") < 0.8 {
                say("direct 0.900000");
                say("kill");
            }
        }

        let pitch = cvars.get_f32("m_pitch");
        if (0.0..0.022).contains(&pitch) {
            say("m_pitch 0.022");
        } else if pitch > -0.022 && pitch < 0.0 {
            say("m_pitch -0.022");
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> CVarRegistry {
        CVarRegistry::new_with_defaults()
    }

    #[test]
    fn ordinary_settings_are_left_alone() {
        let mut watch = CvarWatch::default();
        let mut cvars = registry();
        assert!(watch.check(0.0, false, &cvars).is_empty());
        cvars.set("m_pitch", "-0.022");
        assert!(watch.check(1.0, false, &cvars).is_empty());
    }

    #[test]
    fn it_looks_twice_a_second_and_at_once_on_a_new_map() {
        let mut watch = CvarWatch::default();
        let mut cvars = registry();
        watch.check(10.0, false, &cvars);
        cvars.set("r_drawviewmodel", "0");
        assert!(watch.check(10.5, false, &cvars).is_empty());
        assert_eq!(watch.check(10.51, false, &cvars), ["r_drawviewmodel 1"]);
        watch.new_map();
        assert_eq!(watch.check(10.52, false, &cvars), ["r_drawviewmodel 1"]);
    }

    /// Typed into the original: 3, `0` -> 1, `2.345` within the two seconds -> 0.00, then 1.
    #[test]
    fn a_jump_of_the_sensitivity_is_taken_back() {
        let mut watch = CvarWatch::default();
        let mut cvars = registry();
        cvars.set("sensitivity", "3");
        assert!(watch.check(1.0, false, &cvars).is_empty());
        cvars.set("sensitivity", "0");
        assert_eq!(watch.check(2.0, false, &cvars), ["sensitivity 1"]);
        cvars.set("sensitivity", "2.345");
        assert_eq!(watch.check(3.0, false, &cvars), ["sensitivity 0.00"]);
        cvars.set("sensitivity", "0.00");
        assert_eq!(watch.check(3.6, false, &cvars), ["sensitivity 1"]);
    }

    #[test]
    fn a_slow_change_of_the_sensitivity_stays() {
        let mut watch = CvarWatch::default();
        let mut cvars = registry();
        cvars.set("sensitivity", "3");
        watch.check(1.0, false, &cvars);
        cvars.set("sensitivity", "2");
        assert!(watch.check(2.0, false, &cvars).is_empty());
        cvars.set("sensitivity", "2.1");
        assert!(watch.check(3.0, false, &cvars).is_empty());
        cvars.set("sensitivity", "1");
        assert!(watch.check(4.5, false, &cvars).is_empty());
    }

    #[test]
    fn light_and_view_limits_end_the_game() {
        let mut watch = CvarWatch::default();
        let mut cvars = registry();
        cvars.set("lightgamma", "3");
        cvars.set("direct", "0.5");
        assert!(watch.check(1.0, true, &cvars).is_empty());
        assert_eq!(
            watch.check(2.0, false, &cvars),
            ["lightgamma 2.500000", "kill", "direct 0.900000", "kill"]
        );
        let mut cvars = registry();
        cvars.set("cl_pitchup", "90");
        cvars.set("m_pitch", "0.01");
        assert_eq!(
            watch.check(3.0, false, &cvars),
            ["cl_pitchup 89", "kill", "disconnect", "m_pitch 0.022"]
        );
    }
}
