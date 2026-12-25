//! Borders of the menu's scheme (`vgui2::Border`, vgui2.dll 0x10001b20) and the frame of dots of a
//! control with the focus.

use cs_assets::scheme::{VguiBorderLine, VguiBorderSpec, VguiScheme};
use egui::{Color32, Pos2, Rect, Vec2};

use super::controls::TrackerCtx;
use super::runtime::VguiRuntime;

/// A border of `TrackerScheme.res`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerBorder {
    Button,
    ButtonDepressed,
    /// The black frame of the button that ENTER presses.
    ButtonKeyFocus,
    /// Menus, windows and pages.
    Raised,
    Inset,
    SmallButton,
    SmallButtonDepressed,
    Tab,
    TabActive,
}

impl TrackerBorder {
    const fn name(self) -> &'static str {
        match self {
            Self::Button => "ButtonBorder",
            Self::ButtonDepressed => "ButtonDepressedBorder",
            Self::ButtonKeyFocus => "ButtonKeyFocusBorder",
            Self::Raised => "RaisedBorder",
            Self::Inset => "InsetBorder",
            Self::SmallButton => "ScrollBarButtonBorder",
            Self::SmallButtonDepressed => "ScrollBarButtonDepressedBorder",
            Self::Tab => "TabBorder",
            Self::TabActive => "TabActiveBorder",
        }
    }

    /// The border of the original's scheme, for a game folder without the file.
    fn usual(self) -> VguiBorderSpec {
        let line = |color: &str, offset| VguiBorderLine {
            color: color.into(),
            offset,
        };
        let (bright, dark) = ("BorderBright", "BorderDark");
        let one = |inset, l, r, t, b| VguiBorderSpec {
            inset,
            left: vec![l],
            right: vec![r],
            top: vec![t],
            bottom: vec![b],
        };
        match self {
            Self::Button | Self::Raised | Self::Tab => one(
                [0, 0, 1, 1],
                line(bright, [0, 1]),
                line(dark, [0, 0]),
                line(bright, [0, 1]),
                line(dark, [0, 0]),
            ),
            Self::Inset => one(
                [0, 0, 1, 1],
                line(dark, [0, 1]),
                line(bright, [1, 0]),
                line(dark, [0, 0]),
                line(bright, [0, 0]),
            ),
            Self::ButtonDepressed => one(
                [2, 1, 1, 1],
                line(dark, [0, 1]),
                line(bright, [1, 0]),
                line(dark, [0, 0]),
                line(bright, [0, 0]),
            ),
            Self::SmallButton => one(
                [1, 0, 0, 0],
                line(bright, [0, 1]),
                line(dark, [1, 0]),
                line(bright, [0, 0]),
                line(dark, [0, 0]),
            ),
            Self::SmallButtonDepressed => one(
                [2, 2, 0, 0],
                line(dark, [0, 1]),
                line(bright, [1, 0]),
                line(dark, [0, 0]),
                line(bright, [0, 0]),
            ),
            Self::TabActive => one(
                [0, 0, 1, 0],
                line(bright, [0, 0]),
                line(dark, [1, 0]),
                line(bright, [0, 0]),
                line("ControlBG", [6, 2]),
            ),
            Self::ButtonKeyFocus => {
                let black = || line("BorderSelection", [0, 0]);
                VguiBorderSpec {
                    inset: [0, 0, 1, 1],
                    left: vec![black(), line(bright, [0, 1])],
                    top: vec![black(), line(bright, [1, 0])],
                    right: vec![black(), line(dark, [1, 0])],
                    bottom: vec![black(), line(dark, [1, 1])],
                }
            }
        }
    }

    fn spec(self, scheme: &VguiScheme) -> VguiBorderSpec {
        scheme
            .resolve_border(self.name())
            .cloned()
            .unwrap_or_else(|| self.usual())
    }
}

/// A colour of the scheme by its name.
pub fn tracker_color(rt: &VguiRuntime, name: &str, or: Color32) -> Color32 {
    rt.tracker_scheme
        .resolve_color(name)
        .map_or(or, |[r, g, b, a]| {
            Color32::from_rgba_unmultiplied(r, g, b, a)
        })
}

/// The lines of a border around `size`, each a pixel wide: place, size and the name of the colour.
/// The line at the top leaves out the columns `gap`.
fn lines(spec: &VguiBorderSpec, size: Vec2, gap: Option<(f32, f32)>) -> Vec<(Rect, &str)> {
    let (w, h) = (size.x, size.y);
    let mut out = Vec::new();
    let mut add = |x0: f32, y0: f32, x1: f32, y1: f32, color| {
        if x1 > x0 && y1 > y0 {
            let place = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
            out.push((place, color));
        }
    };
    let each = |side: &[VguiBorderLine]| -> Vec<(f32, f32, f32)> {
        let row =
            |(i, l): (usize, &VguiBorderLine)| (i as f32, l.offset[0] as f32, l.offset[1] as f32);
        side.iter().enumerate().map(row).collect()
    };
    for ((i, from, to), l) in each(&spec.left).into_iter().zip(&spec.left) {
        add(i, from, i + 1.0, h - to, l.color.as_str());
    }
    for ((i, from, to), l) in each(&spec.top).into_iter().zip(&spec.top) {
        if let Some((start, end)) = gap {
            if start > 0.0 {
                add(from, i, start, i + 1.0, l.color.as_str());
            }
            add(end + 1.0, i, w - to, i + 1.0, l.color.as_str());
        } else {
            add(from, i, w - to, i + 1.0, l.color.as_str());
        }
    }
    for ((i, from, to), l) in each(&spec.right).into_iter().zip(&spec.right) {
        add(w - 1.0 - i, from, w - i, h - to, l.color.as_str());
    }
    for ((i, from, to), l) in each(&spec.bottom).into_iter().zip(&spec.bottom) {
        add(from, h - 1.0 - i, w - to, h - i, l.color.as_str());
    }
    out
}

/// Paints a border into `rect`, with a gap at the top above the open page of a window (columns
/// from the left edge of `rect`).
pub fn paint_tracker_border(
    painter: &egui::Painter,
    rt: &VguiRuntime,
    tc: &TrackerCtx<'_>,
    border: TrackerBorder,
    rect: Rect,
    gap: Option<(f32, f32)>,
) {
    let spec = border.spec(&rt.tracker_scheme);
    for (place, name) in lines(&spec, rect.size(), gap) {
        let or = match name {
            "BorderBright" => tc.palette.border_bright,
            "BorderDark" => tc.palette.border_dark,
            "ControlBG" => tc.palette.control_bg,
            _ => Color32::BLACK,
        };
        let color = tracker_color(rt, name, or);
        painter.rect_filled(place.translate(rect.min.to_vec2()), 0.0, color);
    }
}

/// What a border leaves of a control for its contents. The numbers of the file are pixels of the
/// screen (vgui2.dll 0x100019e0, GameUI.dll 0x10048140).
pub fn tracker_border_inside(rt: &VguiRuntime, border: TrackerBorder, rect: Rect) -> Rect {
    let inset = border.spec(&rt.tracker_scheme).inset;
    let [left, top, right, bottom] = inset.map(|n| n as f32);
    Rect::from_min_max(
        rect.min + Vec2::new(left, top),
        rect.max - Vec2::new(right, bottom),
    )
}

/// The dots of `Label::DrawDashedLine` (GameUI.dll 0x1004df50) for one line: they begin at the
/// start, every second one is left out, and the last one is cut off at the end.
fn dots(line: Rect, dot: f32) -> Vec<Rect> {
    let mut out = Vec::new();
    let across = line.width() > line.height();
    let (mut at, end) = if across {
        (line.left(), line.right())
    } else {
        (line.top(), line.bottom())
    };
    while at < end {
        let to = (at + dot).min(end);
        out.push(if across {
            Rect::from_min_max(Pos2::new(at, line.top()), Pos2::new(to, line.bottom()))
        } else {
            Rect::from_min_max(Pos2::new(line.left(), at), Pos2::new(line.right(), to))
        });
        at += 2.0 * dot;
    }
    out
}

/// The dotted frame inside a button or a tab with the focus (0x1004f960 and 0x10050090).
pub fn paint_tracker_focus_frame(painter: &egui::Painter, tc: &TrackerCtx<'_>, rect: Rect) {
    let dot = tc.t(1.0);
    let (x0, y0) = (rect.left() + 3.0, rect.top() + 3.0);
    let (x1, y1) = (rect.right() - 4.0, rect.bottom() - 2.0);
    // egui draws no rectangle that is a pixel wide and a pixel high.
    let mut mesh = egui::Mesh::default();
    for (l, t, r, b) in [
        (x0, y0, x1, y0 + dot),
        (x0, y0, x0 + dot, y1),
        (x0, y1 - dot, x1, y1),
        (x1 - dot, y0, x1, y1),
    ] {
        for place in dots(Rect::from_min_max(Pos2::new(l, t), Pos2::new(r, b)), dot) {
            mesh.add_colored_rect(place, Color32::BLACK);
        }
    }
    painter.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEME: &str = r#"Scheme { Borders {
        ButtonBorder "RaisedBorder"
        RaisedBorder { "inset" "0 0 1 1"
            Left { "1" { "color" "BorderBright" "offset" "0 1" } }
            Right { "1" { "color" "BorderDark" "offset" "0 0" } }
            Top { "1" { "color" "BorderBright" "offset" "0 1" } }
            Bottom { "1" { "color" "BorderDark" "offset" "0 0" } } } } }"#;

    fn place(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
    }

    #[test]
    fn the_border_of_the_file_and_the_built_in_one_are_the_same() {
        let scheme = VguiScheme::parse(SCHEME);
        let spec = TrackerBorder::Button.spec(&scheme);
        assert_eq!(spec, TrackerBorder::Button.usual());
        assert_eq!(
            lines(&spec, Vec2::new(10.0, 6.0), None),
            [
                (place(0.0, 0.0, 1.0, 5.0), "BorderBright"),
                (place(0.0, 0.0, 9.0, 1.0), "BorderBright"),
                (place(9.0, 0.0, 10.0, 6.0), "BorderDark"),
                (place(0.0, 5.0, 10.0, 6.0), "BorderDark"),
            ]
        );
    }

    #[test]
    fn a_page_is_open_at_the_top_under_its_tab() {
        let spec = TrackerBorder::Button.usual();
        let top = |gap| -> Vec<Rect> {
            lines(&spec, Vec2::new(100.0, 50.0), Some(gap))
                .into_iter()
                .filter(|(r, _)| r.top() == 0.0 && r.height() == 1.0)
                .map(|(r, _)| r)
                .collect()
        };
        assert_eq!(
            top((21.0, 39.0)),
            [place(0.0, 0.0, 21.0, 1.0), place(40.0, 0.0, 99.0, 1.0)]
        );
    }

    #[test]
    fn every_second_dot_of_the_focus_frame_is_left_out() {
        assert_eq!(
            dots(place(3.0, 3.0, 8.0, 4.0), 1.0),
            [3.0, 5.0, 7.0].map(|x| place(x, 3.0, x + 1.0, 4.0))
        );
        assert_eq!(
            dots(place(3.0, 3.0, 5.0, 10.0), 2.0),
            [place(3.0, 3.0, 5.0, 5.0), place(3.0, 7.0, 5.0, 9.0)]
        );
    }
}
