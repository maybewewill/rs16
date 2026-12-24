//! Double clicks as the window code of the original finds them (hw.dll `0x1022cfd0`): the second
//! press counts, not its release, within `sdl_double_click_time` milliseconds and
//! `sdl_double_click_size` pixels of the first.

use egui::{Context, Event, Id, PointerButton, Pos2};

#[derive(Debug, Clone, Copy)]
struct Limits {
    time_ms: f64,
    size: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Presses {
    /// The pass whose events are in.
    pass: Option<u64>,
    /// The press a second one can follow.
    first: Option<(f64, Pos2)>,
    /// The double click of this pass.
    double: Option<Pos2>,
}

fn id(what: &str) -> Id {
    Id::unique(("double_click", what))
}

/// Takes over `sdl_double_click_time` and `sdl_double_click_size`.
pub fn set_limits(ctx: &Context, cvars: &cs_cvar::CVarRegistry) {
    let limits = Limits {
        time_ms: f64::from(cvars.get_f32("sdl_double_click_time")),
        size: cvars.get_f32("sdl_double_click_size"),
    };
    ctx.data_mut(|d| d.insert_temp(id("limits"), limits));
}

/// Where the left button was pressed for the second time in this pass, if it was.
pub fn double_press(ctx: &Context) -> Option<Pos2> {
    let pass = ctx.cumulative_pass_nr();
    let limits = ctx.data(|d| d.get_temp(id("limits"))).unwrap_or(Limits {
        time_ms: 400.0,
        size: 2.0,
    });
    let mut presses: Presses = ctx.data(|d| d.get_temp(id("presses"))).unwrap_or_default();
    if presses.pass != Some(pass) {
        presses.pass = Some(pass);
        presses.double = None;
        ctx.input(|input| {
            for event in &input.events {
                let Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } = event
                else {
                    continue;
                };
                let second = presses.first.is_some_and(|(time, at)| {
                    let moved = *pos - at;
                    // The original counts whole milliseconds.
                    ((input.time - time) * 1000.0).round() <= limits.time_ms
                        && moved.x.abs() <= limits.size
                        && moved.y.abs() <= limits.size
                });
                if second {
                    presses.first = None;
                    if *button == PointerButton::Primary {
                        presses.double = Some(*pos);
                    }
                } else {
                    presses.first = Some((input.time, *pos));
                }
            }
        });
        ctx.data_mut(|d| d.insert_temp(id("presses"), presses));
    }
    presses.double
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses at (time in seconds, x); which of them are double clicks.
    fn doubles(cvars: &cs_cvar::CVarRegistry, presses: &[(f64, f32)]) -> Vec<bool> {
        let ctx = Context::default();
        set_limits(&ctx, cvars);
        let mut out = Vec::new();
        for &(time, x) in presses {
            let input = egui::RawInput {
                time: Some(time),
                events: vec![Event::PointerButton {
                    pos: Pos2::new(x, 50.0),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let double = double_press(ui.ctx()).is_some();
                assert_eq!(double_press(ui.ctx()).is_some(), double, "asked twice");
                out.push(double);
            });
            output.textures_delta.clear();
        }
        out
    }

    #[test]
    fn the_second_press_counts_within_the_time_and_the_distance_of_the_cvars() {
        let mut cvars = cs_cvar::CVarRegistry::new_with_defaults();
        // A third press begins anew.
        assert_eq!(
            doubles(&cvars, &[(1.0, 9.0), (1.4, 11.0), (1.5, 11.0), (1.6, 11.0)]),
            [false, true, false, true]
        );
        assert_eq!(doubles(&cvars, &[(1.0, 9.0), (1.41, 9.0)]), [false, false]);
        assert_eq!(doubles(&cvars, &[(1.0, 9.0), (1.1, 12.0)]), [false, false]);
        cvars.set("sdl_double_click_time", "1000");
        cvars.set("sdl_double_click_size", "5");
        assert_eq!(doubles(&cvars, &[(1.0, 9.0), (1.9, 14.0)]), [false, true]);
    }
}
