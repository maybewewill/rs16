//! What the engine itself writes on the screen (`SCR_UpdateScreen`, hw.dll `0x1024d550`): the
//! centre print's time and the box of the `scr_connectmsg` cvars.

use std::borrow::Cow;

use egui::{Rect, Vec2};

/// The centre print `age` seconds after it came (`0x1024ce50`, `0x1024d070`). In a game it is there
/// for `scr_centertime` seconds. After the last round it stays, and is typed with `scr_printspeed`
/// letters a second.
pub fn center_text(
    text: &str,
    age: f64,
    center_time: f64,
    print_speed: f32,
    intermission: bool,
) -> Option<Cow<'_, str>> {
    if !intermission {
        return (age <= center_time).then_some(Cow::Borrowed(text));
    }
    let mut letters = (age * f64::from(print_speed)) as i32;
    let mut out = String::new();
    for c in text.chars() {
        if !matches!(c, '\r' | '\n') {
            if letters < 0 {
                break;
            }
            letters -= 1;
        }
        out.push(c);
    }
    (!out.is_empty()).then_some(Cow::Owned(out))
}

/// Where the box of `scr_connectmsg` stands (`0x1024cec0`). The lines give it its width, but in a
/// film of the original it stays black.
///
/// `lines` are `scr_connectmsg`, `scr_connectmsg1` and `scr_connectmsg2`; `width` measures a text.
/// There is no box while the first begins with a 0.
pub fn connect_box(lines: [&str; 3], screen: Rect, width: impl FnMut(&str) -> f32) -> Option<Rect> {
    if lines[0].starts_with('0') {
        return None;
    }
    let (screen_w, screen_h) = (screen.width() as i32, screen.height() as i32);
    let w = if screen_w <= 270 {
        screen_w - 2
    } else {
        let widest = lines.map(width).into_iter().fold(0.0, f32::max);
        (widest as i32).min(screen_w - 2)
    };
    let h = if screen_h > 14 { 14 } else { screen_h - 2 };
    let x = 1 + (screen_w - w) / 2;
    let y = screen_h - 5 * h - h / 2;
    Some(Rect::from_min_size(
        screen.min + Vec2::new((x - 5) as f32, (y - h / 2) as f32),
        Vec2::new((w + 10) as f32, (4 * h) as f32),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    #[test]
    fn a_centre_print_goes_after_its_time_and_is_typed_after_the_last_round() {
        let at = |age, intermission| {
            center_text("ab\rcd", age, 2.0, 8.0, intermission).map(Cow::into_owned)
        };
        assert_eq!(at(0.0, false).as_deref(), Some("ab\rcd"));
        assert_eq!(at(2.1, false), None);
        // The first letter is there at once, the others follow after an eighth of a second each.
        assert_eq!(at(0.0, true).as_deref(), Some("a"));
        assert_eq!(at(0.13, true).as_deref(), Some("ab\r"));
        assert_eq!(at(0.26, true).as_deref(), Some("ab\rc"));
        assert_eq!(at(60.0, true).as_deref(), Some("ab\rcd"));
        assert_eq!(
            center_text("ab", 60.0, 2.0, 0.0, true).as_deref(),
            Some("a"),
            "speed 0"
        );
    }

    #[test]
    fn the_connect_box_stands_in_the_lower_part_of_the_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
        let width = |text: &str| text.len() as f32 * 10.0;
        assert_eq!(connect_box(["0", "x", "y"], screen, width), None);
        assert_eq!(connect_box(["0 left", "x", "y"], screen, width), None);
        let got = connect_box(["hello", "0", "there you"], screen, width).expect("a box");
        assert_eq!(
            got,
            Rect::from_min_size(Pos2::new(463.0, 684.0), Vec2::new(100.0, 56.0))
        );
        // A wide line stops at the screen.
        let long = "x".repeat(300);
        let wide = connect_box([&long, "0", "0"], screen, width).expect("a box");
        assert_eq!(wide.width(), 1032.0);
    }
}
