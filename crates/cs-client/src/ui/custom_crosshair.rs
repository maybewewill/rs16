//! The custom crosshair (`cl_crosshair_custom 1`): the crosshairs of CS2 with its cvars. There are
//! two ways to count sizes, see [`Crosshair::sizes`]. Both were compared with measured pictures of
//! CS2: crosshairrestore.com for the older one, github.com/Softhe/cs2-crosshair for the newer.

use cs_cvar::CVarRegistry;
use cs_cvar::crosshair_code::{BASE_GAP, Crosshair};
use egui::{Color32, Pos2, Rect, Stroke, Vec2};

use super::{CrosshairInputs, CrosshairState};

/// `cl_crosshaircolor` 0 to 4; 5 is `cl_crosshaircolor_r/g/b`.
pub const COLORS: [(&str, [u8; 3]); 5] = [
    ("Red", [250, 50, 50]),
    ("Green", [50, 250, 50]),
    ("Yellow", [250, 250, 50]),
    ("Blue", [50, 50, 250]),
    ("Cyan", [50, 250, 250]),
];
pub const CUSTOM_COLOR: i32 = COLORS.len() as i32;

/// `cl_crosshairstyle` by the names CS2 has for them.
pub const STYLES: [&str; 10] = [
    "Dynamic cross",
    "Dynamic circle",
    "Dynamic cross, splits",
    "Static circle",
    "Static cross",
    "Static cross, opens firing",
    "Dot",
    "Static cross, dynamic ring",
    "Static square",
    "Static quarter ring",
];

/// What opens a crosshair of this style: movement, jumps and fire, or fire alone.
pub fn opens(style: i32) -> (bool, bool) {
    (matches!(style, 0 | 1 | 2 | 7), style == 5)
}

/// The crosshair of the original at this moment, in 1/480 of the screen height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opened {
    /// From the middle to its lines.
    pub spread: f32,
    /// What this weapon has of it at rest.
    pub rest: f32,
}

impl Opened {
    pub fn at_rest(weapon_id: u8) -> Self {
        let rest = CrosshairState::weapon_table(weapon_id).0 as f32;
        Self { spread: rest, rest }
    }
}

/// A circle, or the four arcs of one, `arc` of a right angle long.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ring {
    /// To the outer edge.
    radius: f32,
    width: f32,
    arc: f32,
}

/// What a crosshair is made of, on whole pixels. A share of its opacity goes with every rectangle.
#[derive(Debug, Clone, PartialEq)]
struct Parts {
    middle: Pos2,
    rects: Vec<(Rect, f32)>,
    ring: Option<Ring>,
}

/// The lines mirror each other around the square where they cross; one of odd thickness cannot lie
/// on the edge between two pixels. CS2 moves it half a pixel to the left and up, and moved it to
/// the right and down while it counted like CS:GO.
fn parts(crosshair: &Crosshair, center: Pos2, height: f32, opened: Opened) -> Parts {
    let mut sizes = crosshair.sizes(height);
    if crosshair.on("cl_crosshairgap_useweaponvalue") {
        sizes.distance += opened.rest - BASE_GAP;
    }
    let (len, thick) = (sizes.length, sizes.thickness);
    let half = (thick * 0.5).ceil();
    let before = if sizes.in_pixels { half } else { thick - half };
    let square = Rect::from_min_size(center.floor() - Vec2::splat(before), Vec2::splat(thick));
    let mut out = Parts {
        middle: square.center(),
        rects: Vec::new(),
        ring: None,
    };
    if thick <= 0.0 {
        return out;
    }
    let t_shape = crosshair.on("cl_crosshair_t");
    let mut cross = |distance: f32, len: f32, alpha: f32| {
        if len <= 0.0 {
            return;
        }
        let gap = if sizes.in_pixels {
            distance.max(0.0)
        } else {
            distance
        } - half;
        let (wide, tall) = (Vec2::new(len, thick), Vec2::new(thick, len));
        let far = gap + len;
        let lines = [
            Rect::from_min_size(square.min - Vec2::new(far, 0.0), wide),
            Rect::from_min_size(square.right_top() + Vec2::new(gap, 0.0), wide),
            Rect::from_min_size(square.left_bottom() + Vec2::new(0.0, gap), tall),
            Rect::from_min_size(square.min - Vec2::new(0.0, far), tall),
        ];
        let count = if t_shape { 3 } else { 4 };
        out.rects.extend(lines[..count].iter().map(|r| (*r, alpha)));
    };
    let dot = crosshair.on("cl_crosshairdot");
    let limit = crosshair.get("cl_crosshair_dynamic_spread_limit") * sizes.scale;
    let pixels = |units: f32| (units * height / 480.0).round_ties_even();
    let more = pixels((opened.spread - opened.rest).max(0.0));
    let spread = pixels(opened.spread)
        .min(limit.round())
        .max(if dot { thick } else { 0.0 });
    let still = sizes.distance;
    // A ring of one pixel at least, and never a point.
    let circle = |distance: f32| Ring {
        radius: distance + thick,
        width: (thick - 1.0).max(1.0),
        arc: 1.0,
    };
    let arcs = |distance: f32, arc: f32| Ring {
        radius: distance + thick,
        width: thick,
        arc,
    };
    match crosshair.get("cl_crosshairstyle") as i32 {
        0 => cross(spread, len, 1.0),
        1 => out.ring = Some(circle(spread)),
        2 => {
            let split = crosshair.get("cl_crosshair_dynamic_splitdist") * sizes.scale;
            if more > split {
                let ratio = crosshair.get("cl_crosshair_dynamic_maxdist_splitratio");
                let inner = ((1.0 - ratio) * len).ceil();
                let of = |name| crosshair.get(name);
                cross(still, inner, of("cl_crosshair_dynamic_splitalpha_innermod"));
                cross(
                    still + more + inner,
                    len - inner,
                    of("cl_crosshair_dynamic_splitalpha_outermod"),
                );
            } else {
                cross(still + more, len, 1.0);
            }
        }
        3 => out.ring = Some(circle(still.max(1.0))),
        5 => cross(still + more, len, 1.0),
        6 => {}
        7 => {
            cross(still, len, 1.0);
            out.ring = Some(arcs(spread, 0.5));
        }
        8 => {
            let wide = still.max(0.0) * 2.0;
            // Around a dot of odd thickness it is odd as well.
            let inner = if dot && thick % 2.0 == 1.0 {
                Rect::from_center_size(square.center(), Vec2::splat(wide + 1.0))
            } else {
                Rect::from_center_size(center.floor(), Vec2::splat(wide))
            };
            let outer = inner.expand(thick);
            let (w, h) = (outer.width(), outer.height());
            for (at, size) in [
                (outer.min, Vec2::new(w, thick)),
                (Pos2::new(outer.min.x, inner.max.y), Vec2::new(w, thick)),
                (outer.min, Vec2::new(thick, h)),
                (Pos2::new(inner.max.x, outer.min.y), Vec2::new(thick, h)),
            ] {
                out.rects.push((Rect::from_min_size(at, size), 1.0));
            }
        }
        9 => {
            let arc = crosshair.get("cl_crosshair_dynamic_maxdist_splitratio");
            out.ring = Some(arcs(still.max(1.0), arc));
        }
        _ => cross(still, len, 1.0),
    }
    if dot || crosshair.get("cl_crosshairstyle") == 6.0 {
        out.rects.push((square, 1.0));
    }
    out
}

/// What is left of a rectangle without some others.
fn without(rect: Rect, others: impl IntoIterator<Item = Rect>) -> Vec<Rect> {
    let mut left = vec![rect];
    for cut in others {
        left = left
            .into_iter()
            .flat_map(|r| {
                let both = r.intersect(cut);
                if !both.is_positive() {
                    return vec![r];
                }
                let piece =
                    |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                let mut pieces = vec![
                    piece(r.min.x, r.min.y, r.max.x, both.min.y),
                    piece(r.min.x, both.max.y, r.max.x, r.max.y),
                    piece(r.min.x, both.min.y, both.min.x, both.max.y),
                    piece(both.max.x, both.min.y, r.max.x, both.max.y),
                ];
                pieces.retain(Rect::is_positive);
                pieces
            })
            .collect();
    }
    left
}

fn paint_ring(painter: &egui::Painter, middle: Pos2, ring: Ring, more: f32, color: Color32) {
    let stroke = Stroke::new(ring.width + more, color);
    let radius = ring.radius - ring.width * 0.5;
    if ring.arc >= 1.0 {
        painter.circle_stroke(middle, radius, stroke);
        return;
    }
    use std::f32::consts::FRAC_PI_2;
    let half = (ring.arc * FRAC_PI_2 * 0.5 + more * 0.5 / radius).min(FRAC_PI_2 * 0.5);
    let steps = (radius * half).ceil().clamp(4.0, 64.0) as i32;
    for quarter in 0..4 {
        let diagonal = (quarter as f32 + 0.5) * FRAC_PI_2;
        let points = (-steps..=steps)
            .map(|i| middle + Vec2::angled(diagonal + half * i as f32 / steps as f32) * radius)
            .collect();
        painter.add(egui::Shape::line(points, stroke));
    }
}

/// `night_vision`: red like the original, for the picture is green.
pub fn paint(
    painter: &egui::Painter,
    crosshair: &Crosshair,
    center: Pos2,
    height: f32,
    opened: Opened,
    night_vision: bool,
) {
    let of = |name: &str| crosshair.get(name);
    let byte = |name: &str| of(name) as u8;
    let sizes = crosshair.sizes(height);
    let [r, g, b] = match byte("cl_crosshaircolor") {
        _ if night_vision => COLORS[0].1,
        preset if usize::from(preset) < COLORS.len() => COLORS[usize::from(preset)].1,
        _ => [
            byte("cl_crosshaircolor_r"),
            byte("cl_crosshaircolor_g"),
            byte("cl_crosshaircolor_b"),
        ],
    };
    let alpha = if crosshair.on("cl_crosshairusealpha") {
        of("cl_crosshairalpha") / 255.0
    } else {
        1.0
    };
    let mode = byte("cl_crosshair_drawoutline");
    let wide = match of("cl_crosshair_outlinethickness") {
        w if mode > 0 && w > 0.0 => w.round().max(1.0),
        _ => 0.0,
    };
    // Counted like CS:GO, the outline is as strong as the lines.
    let edge_alpha =
        of("cl_crosshairoutline_a") / 255.0 * if sizes.in_pixels { 1.0 } else { alpha };
    let edge = ["_r", "_g", "_b"].map(|c| byte(&format!("cl_crosshairoutline{c}")));
    let mix = |[r, g, b]: [u8; 3], a: f32| {
        Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
    };

    let parts = parts(crosshair, center, height, opened);
    let grown = |r: &Rect| {
        let after = if mode == 2 { 0.0 } else { wide };
        Rect::from_min_max(r.min - Vec2::splat(wide), r.max + Vec2::splat(after))
    };
    if let Some(ring) = parts.ring {
        if wide > 0.0 {
            let (more, shift) = if mode == 2 {
                (wide, wide * 0.5)
            } else {
                (wide * 2.0, 0.0)
            };
            let middle = parts.middle - Vec2::splat(shift);
            paint_ring(painter, middle, ring, more, mix(edge, edge_alpha));
        }
        paint_ring(painter, parts.middle, ring, 0.0, mix([r, g, b], alpha));
    }
    // Every pixel once, or lines that cross would be stronger there.
    let rects = &parts.rects;
    if wide > 0.0 {
        for (i, (rect, share)) in rects.iter().enumerate() {
            let lines = rects.iter().map(|(r, _)| *r);
            let done = rects[..i].iter().map(|(r, _)| grown(r));
            for piece in without(grown(rect), lines.chain(done)) {
                painter.rect_filled(piece, 0.0, mix(edge, edge_alpha * share));
            }
        }
    }
    for (i, (rect, share)) in rects.iter().enumerate() {
        let strength = alpha * share;
        for piece in without(*rect, rects[..i].iter().map(|(r, _)| *r)) {
            if wide > 0.0 && strength < 1.0 {
                let through = if sizes.in_pixels { 1.0 - strength } else { 1.0 };
                painter.rect_filled(piece, 0.0, mix(edge, edge_alpha * share * through));
            }
            painter.rect_filled(piece, 0.0, mix([r, g, b], strength));
        }
    }
}

/// One picture of the custom crosshair. How far it opens is the work of the original's crosshair.
pub(super) fn draw(
    ctx: &egui::Context,
    cvars: &CVarRegistry,
    state: &mut CrosshairState,
    inputs: &CrosshairInputs,
) {
    let crosshair = Crosshair::from_cvars(cvars);
    let (dynamic, firing) = opens(crosshair.get("cl_crosshairstyle") as i32);
    let screen = ctx.content_rect();
    let moved = CrosshairInputs { dynamic, ..*inputs };
    state.compute_geometry(&moved, "", screen.width().round() as i32);
    let mut opened = Opened::at_rest(inputs.weapon_id);
    if dynamic || firing {
        opened.spread = state.crosshair_dist;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("cs16_crosshair"),
    ));
    let (center, height) = (screen.center(), screen.height());
    paint(
        &painter,
        &crosshair,
        center,
        height,
        opened,
        inputs.night_vision,
    );
}

#[cfg(test)]
mod tests {
    use cs_cvar::crosshair_code::SETTINGS;

    use super::*;
    use crate::ui::draw_crosshair_vgui;

    const AK47: CrosshairInputs = CrosshairInputs {
        weapon_id: 28,
        weapon_flags: 0,
        on_ground: true,
        ducking: false,
        speed: 0.0,
        shots_fired: 0,
        night_vision: false,
        dynamic: false,
        hide_hud: 0,
    };
    const RUN: CrosshairInputs = CrosshairInputs {
        speed: 250.0,
        ..AK47
    };
    const FIRE: CrosshairInputs = CrosshairInputs {
        shots_fired: 1,
        ..AK47
    };

    fn cvars(values: &[(&str, f32)]) -> CVarRegistry {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("cl_crosshair_custom", "1");
        for (name, value) in values {
            assert!(cvars.get(name).is_some(), "{name}");
            cvars.set(name, value.to_string());
        }
        cvars
    }

    /// The last of some pictures.
    fn painted(cvars: &CVarRegistry, size: Vec2, pictures: &[CrosshairInputs]) -> Vec<egui::Shape> {
        // One for the thread: a new context loads its fonts.
        thread_local!(static CTX: egui::Context = egui::Context::default());
        let ctx = CTX.with(Clone::clone);
        let mut state = CrosshairState::default();
        let mut shapes = Vec::new();
        for inputs in pictures {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            });
            draw_crosshair_vgui(&ctx, cvars, &mut state, inputs);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            shapes = out.shapes.iter().map(|s| s.shape.clone()).collect();
        }
        shapes
    }

    /// The colors around the middle, from 32 pixels left of and above it.
    fn picture(
        cvars: &CVarRegistry,
        size: Vec2,
        pictures: &[CrosshairInputs],
    ) -> Vec<[Color32; 64]> {
        let mut out = vec![[Color32::TRANSPARENT; 64]; 64];
        let from = (size * 0.5).floor() - Vec2::splat(32.0);
        for shape in painted(cvars, size, pictures) {
            let egui::Shape::Rect(r) = shape else {
                panic!("{shape:?}")
            };
            for v in [r.rect.min.x, r.rect.min.y, r.rect.max.x, r.rect.max.y] {
                assert_eq!(v.fract(), 0.0, "not on whole pixels");
            }
            for (y, row) in out.iter_mut().enumerate() {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let at = from + Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    if r.rect.contains(at.to_pos2()) {
                        *pixel = pixel.blend(r.fill);
                    }
                }
            }
        }
        out
    }

    /// The row through the middle: `#` a line, `o` its outline.
    fn row(cvars: &CVarRegistry, size: Vec2, pictures: &[CrosshairInputs], at: usize) -> String {
        let sign = |c: &Color32| match c.to_array() {
            [0, 0, 0, 0] => '.',
            [0, 0, 0, _] => 'o',
            _ => '#',
        };
        picture(cvars, size, pictures)[at]
            .iter()
            .map(sign)
            .collect()
    }

    const HD: Vec2 = Vec2::new(1920.0, 1080.0);

    #[test]
    fn counted_like_csgo_it_has_the_sizes_measured_in_cs2() {
        // (screen, size, thickness, gap) -> the row through the middle
        for (size, [length, thick, gap], expected) in [
            (HD, [2.1, 0.3, -2.0], "#####..#..#####"),
            (Vec2::new(1280.0, 960.0), [2.1, 0.3, -2.0], "####..#..####"),
            (HD, [2.0, 0.5, -2.0], "####..#..####"),
            // -4 lets the lines touch, -5 lets them overlap by a pixel.
            (HD, [2.0, 1.0, -4.0], "##########"),
            (HD, [2.0, 1.0, -5.0], "########"),
        ] {
            let cvars = cvars(&[
                ("cl_crosshairsize", length),
                ("cl_crosshairthickness", thick),
                ("cl_crosshairgap", gap),
                ("cl_crosshairdot", 1.0),
            ]);
            let row = row(&cvars, size, &[AK47], 32);
            assert_eq!(row.trim_matches('.'), expected, "{size} {gap}");
        }
    }

    #[test]
    fn counted_in_pixels_it_has_the_sizes_measured_in_cs2() {
        // The pictures of github.com/Softhe/cs2-crosshair, docs/RENDERING_CALIBRATION.md.
        for (thick, gap, made_for, width) in [
            (1.0, 2.0, 1080.0, 7),
            (2.0, 2.0, 1080.0, 8),
            (3.0, 2.0, 1080.0, 7),
            (2.0, 4.0, 1080.0, 12),
            (1.0, 2.0, 810.0, 11),
        ] {
            let cvars = cvars(&[
                ("cl_crosshair_screen_height", made_for),
                ("cl_crosshairsize", 2.0),
                ("cl_crosshairthickness", thick),
                ("cl_crosshairgap", gap),
                ("cl_crosshairdot", 1.0),
            ]);
            let row = row(&cvars, HD, &[AK47], 31);
            assert_eq!(
                row.trim_matches('.').len(),
                width,
                "{thick} {gap} {made_for}"
            );
            // An odd line stands half a pixel to the left.
            let left = 32 - row.find('#').unwrap();
            assert_eq!(left, width.div_ceil(2));
        }
    }

    #[test]
    fn it_is_symmetric_whatever_the_sizes() {
        for size in [
            Vec2::new(1280.0, 800.0),
            HD,
            Vec2::new(1366.0, 768.0),
            Vec2::new(1281.0, 801.0),
        ] {
            for (style, made_for) in [(4, 0.0), (2, 0.0), (4, 1080.0), (8, 1080.0), (8, 0.0)] {
                for tenths in (0..40).step_by(3) {
                    let units = tenths as f32 * 0.1 * if made_for > 0.0 { 2.0 } else { 1.0 };
                    for gap in [-5.0, 0.0, 3.0] {
                        let cvars = cvars(&[
                            ("cl_crosshairstyle", style as f32),
                            ("cl_crosshair_screen_height", made_for),
                            ("cl_crosshairsize", units),
                            ("cl_crosshairthickness", units),
                            ("cl_crosshairgap", gap),
                            ("cl_crosshairdot", 1.0),
                            ("cl_crosshair_drawoutline", 1.0),
                        ]);
                        let picture = picture(&cvars, size, &[AK47, RUN]);
                        let used: Vec<usize> = (0..64)
                            .filter(|x| picture.iter().any(|row| row[*x] != Color32::TRANSPARENT))
                            .collect();
                        let Some((first, last)) = used.first().zip(used.last()) else {
                            continue;
                        };
                        let what = format!("{size} {style} {made_for} {units} {gap}");
                        assert!((first + last).abs_diff(63) <= 1, "{what}");
                        for y in 0..64 {
                            for x in *first..=*last {
                                let mirrored = picture[y][first + last - x];
                                assert_eq!(picture[y][x], mirrored, "{what}");
                                let other = picture.get(x).and_then(|row| row.get(y));
                                assert_eq!(Some(&picture[y][x]), other, "{what}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn styles_open_with_what_they_should() {
        let hd = |cvars: &CVarRegistry, now: CrosshairInputs| painted(cvars, HD, &[AK47, now]);
        for (style, runs, fires) in [
            (0, true, true),
            (1, true, true),
            (2, true, true),
            (3, false, false),
            (4, false, false),
            (5, false, true),
            (6, false, false),
            (7, true, true),
            (8, false, false),
            (9, false, false),
            // None of them: like 4.
            (77, false, false),
            (-3, false, false),
        ] {
            let cvars = cvars(&[("cl_crosshairstyle", style as f32)]);
            let still = hd(&cvars, AK47);
            assert!(!still.is_empty(), "{style}");
            assert_eq!(hd(&cvars, RUN) != still, runs, "{style}");
            assert_eq!(hd(&cvars, FIRE) != still, fires, "{style}");
        }
    }

    #[test]
    fn every_setting_can_be_seen() {
        // A pistol with a wide crosshair of its own.
        let p228 = |inputs| CrosshairInputs {
            weapon_id: 1,
            ..inputs
        };
        let pictures = [AK47, RUN, FIRE].map(p228);
        let seen = |values: &[(&str, f32)]| painted(&cvars(values), HD, &pictures);
        for setting in SETTINGS {
            // Not a part of this crosshair but of the scope.
            if setting.cvar == "cl_crosshair_sniper_width" {
                continue;
            }
            let different = (0..STYLES.len()).any(|style| {
                [0.0, 1080.0].into_iter().any(|made_for| {
                    let base = [
                        ("cl_crosshairstyle", style as f32),
                        ("cl_crosshair_screen_height", made_for),
                        ("cl_crosshairsize", 20.0),
                        ("cl_crosshairthickness", 3.0),
                        ("cl_crosshairgap", 5.0),
                        ("cl_crosshair_drawoutline", 1.0),
                        ("cl_crosshaircolor", 5.0),
                        ("cl_crosshair_dynamic_splitdist", 0.0),
                    ];
                    let mut other = base.to_vec();
                    other.push((setting.cvar, setting.max as f32));
                    let mut third = base.to_vec();
                    third.push((setting.cvar, setting.min.max(0.0) as f32));
                    seen(&other) != seen(&third)
                })
            });
            assert!(different, "{}", setting.cvar);
        }
    }

    #[test]
    fn lines_split_when_they_are_wide_open() {
        let cvars = cvars(&[
            ("cl_crosshairstyle", 2.0),
            ("cl_crosshairsize", 4.0),
            ("cl_crosshairgap", -4.0),
            ("cl_crosshair_dynamic_splitdist", 1.0),
            ("cl_crosshair_dynamic_maxdist_splitratio", 0.25),
        ]);
        let still = row(&cvars, HD, &[AK47], 32);
        assert_eq!(still.trim_matches('.'), "#########.#########");
        // Two units further for a running AK-47: 7 pixels of the 9 stay, 2 move out by 4.
        let open = row(&cvars, HD, &[AK47, RUN], 32);
        assert_eq!(open.trim_matches('.'), "##....#######.#######....##");
    }

    #[test]
    fn colour_outline_dot_and_t_shape_follow_the_cvars() {
        let color = |r, g, b, a| Color32::from_rgba_unmultiplied(r, g, b, a);
        let plain = picture(&cvars(&[]), HD, &[AK47]);
        // Half way along the right line.
        assert_eq!(plain[32][32 + 10], color(50, 250, 50, 200));
        assert_eq!(plain[32 - 10][32], color(50, 250, 50, 200));
        assert_eq!(plain[32][32], Color32::TRANSPARENT);
        let mut values = vec![
            ("cl_crosshairdot", 1.0),
            ("cl_crosshair_t", 1.0),
            ("cl_crosshair_drawoutline", 1.0),
            ("cl_crosshaircolor", 5.0),
            ("cl_crosshaircolor_r", 1.0),
            ("cl_crosshaircolor_g", 2.0),
            ("cl_crosshaircolor_b", 999.0),
            ("cl_crosshairusealpha", 0.0),
            ("cl_crosshairoutline_r", 90.0),
        ];
        let full = picture(&cvars(&values), HD, &[AK47]);
        let (line, edge) = (color(1, 2, 255, 255), color(90, 0, 0, 255));
        assert_eq!(full[32][32], line);
        assert_eq!(full[32 - 10][32], Color32::TRANSPARENT);
        assert_eq!(
            [full[31][42], full[32][42], full[33][42], full[34][42]],
            [edge, line, edge, Color32::TRANSPARENT]
        );
        values.push(("cl_crosshair_drawoutline", 2.0));
        let half = picture(&cvars(&values), HD, &[AK47]);
        assert_eq!(
            [half[31][42], half[32][42], half[33][42]],
            [edge, line, Color32::TRANSPARENT]
        );
        let green = CrosshairInputs {
            night_vision: true,
            ..AK47
        };
        let shown = picture(&cvars(&values), HD, &[green]);
        assert_eq!(shown[32][32], color(250, 50, 50, 255));
    }

    #[test]
    fn scoped_rifles_have_none() {
        for (fov, weapon) in [(90, 18), (40, 18), (90, 3), (40, 8), (55, 24)] {
            let drawn = crate::ui::should_draw_dynamic_crosshair(fov, weapon);
            assert!(!drawn, "{fov} {weapon}");
        }
        let mut off = cvars(&[]);
        off.set("crosshair", "0");
        assert!(painted(&off, HD, &[AK47]).is_empty());
    }

    #[test]
    fn switched_off_the_original_crosshair_is_what_it_was() {
        let inputs = CrosshairInputs {
            speed: 250.0,
            shots_fired: 2,
            dynamic: true,
            ..AK47
        };
        let size = Vec2::new(1280.0, 800.0);
        let shown = |cvars: &CVarRegistry| -> Vec<Rect> {
            let shapes = painted(cvars, size, &[inputs]);
            let rects = shapes.iter().map(|s| match s {
                egui::Shape::Rect(r) => r.rect,
                other => panic!("{other:?}"),
            });
            rects.collect()
        };
        let mut cvars = CVarRegistry::new_with_defaults();
        // `client.dll` `0x10043ff0` for a running AK-47 that fired: distance 4 * 1.5, bars of 5,
        // twice as large on a screen 1280 wide.
        let rect = |x, y, w, h| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let original = [
            rect(619.0, 400.0, 10.0, 1.0),
            rect(652.0, 400.0, 10.0, 1.0),
            rect(640.0, 412.0, 1.0, 10.0),
            rect(640.0, 379.0, 1.0, 10.0),
        ];
        assert_eq!(shown(&cvars), original);
        // `cl_crosshair_t` is older than the custom crosshair and is for both.
        for setting in SETTINGS.iter().filter(|s| s.cvar != "cl_crosshair_t") {
            cvars.set(setting.cvar, setting.max.to_string());
        }
        assert_eq!(shown(&cvars), original);
    }
}
