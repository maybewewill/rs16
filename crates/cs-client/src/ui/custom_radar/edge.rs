//! The thin line around the shape of the map: traced once from its picture, drawn under it.

use egui::{Color32, Pos2};
use glam::Vec2;

use super::ink::Ink;
use super::lens::Lens;

/// Slits up to twice as wide as this many texels are closed first: with lines on both sides they
/// would look like scratches.
const CLOSED: usize = 3;
/// Holes and islands that are thinner than this many texels get no line.
const THIN: f32 = 4.0;
/// How far, in texels, the line may be beside the steps of the texels: a slanted wall is less.
const BESIDE: f32 = 1.0;
/// Sides of steps up to this long count by their middle.
const STEP: f32 = 4.0;
/// Points of a piece that is looked at as a whole when the line is drawn.
const PIECE: usize = 24;
/// A picture with more corners than this is no map but noise, and gets no line.
const MOST_CORNERS: usize = 300_000;
const MOST_POINTS: usize = 30_000;

#[derive(Debug, Clone)]
struct Piece {
    min: Vec2,
    max: Vec2,
    /// Places in the world, and the way across the line there, longer in a bend.
    points: Vec<[Vec2; 2]>,
}

#[derive(Debug, Clone, Default)]
pub struct Edges(Vec<Piece>);

impl Edges {
    /// `full` says of each texel of a picture whether the map is there, `uv` where a place of the
    /// world is in the picture.
    pub(super) fn of(
        size: [usize; 2],
        mut full: Vec<bool>,
        uv: impl Fn([f32; 2]) -> [f32; 2],
    ) -> Self {
        let [width, height] = size;
        if width == 0 || height == 0 || full.len() != width * height {
            return Self::default();
        }
        spread(&mut full, size, true);
        spread(&mut full, size, false);
        let Some(loops) = trace(&full, size) else {
            return Self::default();
        };
        // `uv` backwards.
        let uv = |x: f32, y: f32| Vec2::from_array(uv([x, y]));
        let (zero, far) = (uv(0.0, 0.0), 1024.0);
        let (a, b) = ((uv(far, 0.0) - zero) / far, (uv(0.0, far) - zero) / far);
        let area = a.perp_dot(b);
        if !zero.is_finite() || !area.is_finite() || area == 0.0 {
            return Self::default();
        }
        let sides = Vec2::new(width as f32, height as f32);
        let world = |texel: Vec2| {
            let from = texel / sides - zero;
            Vec2::new(from.perp_dot(b), a.perp_dot(from)) / area
        };
        let mut out = Self::default();
        let mut points = 0;
        for corners in loops.iter().filter(|l| !is_thin(l)) {
            let corners = simple(&smooth(corners));
            let corners: Vec<Vec2> = corners.into_iter().map(world).collect();
            points += corners.len();
            if points > MOST_POINTS {
                return Self::default();
            }
            out.add(&corners);
        }
        out
    }

    fn add(&mut self, corners: &[Vec2]) {
        let count = corners.len();
        if count < 3 {
            return;
        }
        let point = |i: usize| {
            let [before, at, after] = [i + count - 1, i, i + 1].map(|i| corners[i % count]);
            let a = (at - before).normalize_or_zero().perp();
            let b = (after - at).normalize_or_zero().perp();
            // Long enough that the sides of the line stay as far apart in the bend.
            let across = (a + b) / (1.0 + a.dot(b)).max(0.4);
            [at, across]
        };
        for start in (0..count).step_by(PIECE) {
            // The first of the next one too, and at the end the first of all.
            let points: Vec<_> = (start..=(start + PIECE).min(count)).map(point).collect();
            let places = || points.iter().map(|p| p[0]);
            self.0.push(Piece {
                min: places().fold(Vec2::INFINITY, Vec2::min),
                max: places().fold(Vec2::NEG_INFINITY, Vec2::max),
                points,
            });
        }
    }

    /// `width` pixels at every zoom, as far as it is on the panel.
    pub(super) fn draw(&self, ink: &mut Ink, lens: &Lens, width: f32, color: Color32) {
        let reach = lens.half * lens.units_per_pixel * if lens.square { 1.4143 } else { 1.0 };
        let mut line: Vec<Option<(Pos2, egui::Vec2)>> = Vec::new();
        for piece in &self.0 {
            let nearest = lens.middle.clamp(piece.min, piece.max);
            if nearest.distance(lens.middle) > reach {
                continue;
            }
            line.push(None);
            for ends in piece.points.windows(2) {
                let [from, to] = [ends[0], ends[1]].map(|[at, _]| lens.offset(at.extend(0.0)));
                let Some((start, end)) = lens.clip(from, to) else {
                    continue;
                };
                // Cut at the rim it ends straight, not with the bend of the corner outside.
                let way = (ends[1][0] - ends[0][0]).normalize_or_zero();
                let point = |t: f32, whole: bool, across: Vec2| {
                    let across = if whole { across } else { way.perp() };
                    (lens.center + from + (to - from) * t, lens.turn(across))
                };
                if line.last().is_none_or(Option::is_none) || start > 0.0 {
                    line.push(None);
                    line.push(Some(point(start, start <= 0.0, ends[0][1])));
                }
                line.push(Some(point(end, end >= 1.0, ends[1][1])));
                if end < 1.0 {
                    line.push(None);
                }
            }
        }
        ink.line(line.len(), false, width, color, |i| line[i]);
    }

    #[cfg(test)]
    pub(super) fn places(&self) -> impl Iterator<Item = Vec2> {
        self.0.iter().flat_map(|p| &p.points).map(|p| p[0])
    }
}

/// Gives `value` to every texel that has one with it nearby.
fn spread(full: &mut [bool], [width, height]: [usize; 2], value: bool) {
    let rows = (0..height).map(|y| (y * width, 1, width));
    let columns = (0..width).map(|x| (x, width, height));
    let mut old = Vec::with_capacity(width.max(height));
    for (start, step, count) in rows.chain(columns) {
        old.clear();
        old.extend((0..count).map(|i| full[start + i * step]));
        let mut walk = |indices: &mut dyn Iterator<Item = usize>| {
            let mut since = CLOSED + 1;
            for i in indices {
                since = if old[i] == value { 0 } else { since + 1 };
                if since <= CLOSED {
                    full[start + i * step] = value;
                }
            }
        };
        walk(&mut (0..count));
        walk(&mut (0..count).rev());
    }
}

/// The corners of the borders between full and empty texels, each border a loop with the full ones
/// on the same side. `None` for noise.
fn trace(full: &[bool], [width, height]: [usize; 2]) -> Option<Vec<Vec<Vec2>>> {
    const WAYS: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let is_full = |x: isize, y: isize| {
        let inside = x >= 0 && y >= 0 && x < width as isize && y < height as isize;
        inside && full[y as usize * width + x as usize]
    };
    // Bit `w`: a border goes on from this corner of a texel in the way `w`.
    let across = width + 1;
    let mut ways = vec![0u8; across * (height + 1)];
    for y in 0..height {
        for x in 0..width {
            if !full[y * width + x] {
                continue;
            }
            let (px, py) = (x as isize, y as isize);
            for (empty, corner, way) in [
                (!is_full(px, py - 1), y * across + x, 0),
                (!is_full(px + 1, py), y * across + x + 1, 1),
                (!is_full(px, py + 1), (y + 1) * across + x + 1, 2),
                (!is_full(px - 1, py), (y + 1) * across + x, 3),
            ] {
                ways[corner] |= u8::from(empty) << way;
            }
        }
    }
    let mut loops = Vec::new();
    let mut count = 0;
    for start in 0..ways.len() {
        while ways[start] != 0 {
            let mut corners = Vec::new();
            let mut at = start;
            let mut last = usize::MAX;
            loop {
                // Full texels that only touch at a corner are not one.
                let turns = [1, 0, 3, 2].map(|turn| (last.wrapping_add(turn)) % 4);
                let Some(way) = turns.into_iter().find(|w| ways[at] >> w & 1 != 0) else {
                    break;
                };
                ways[at] &= !(1 << way);
                if way != last {
                    corners.push(Vec2::new((at % across) as f32, (at / across) as f32));
                    count += 1;
                    if count > MOST_CORNERS {
                        return None;
                    }
                }
                last = way;
                let (dx, dy) = WAYS[way];
                at = at.wrapping_add_signed(dy * across as isize + dx);
                if at == start {
                    break;
                }
            }
            loops.push(corners);
        }
    }
    Some(loops)
}

/// Twice the area over the length around is about how thin a shape is.
fn is_thin(corners: &[Vec2]) -> bool {
    let next = |i: usize| corners[(i + 1) % corners.len()];
    let sides = || corners.iter().enumerate();
    let area: f32 = sides().map(|(i, c)| c.perp_dot(next(i))).sum();
    let around: f32 = sides().map(|(i, c)| c.distance(next(i))).sum();
    area.abs() < THIN * around
}

/// The loop without the steps of slanted walls: short sides become their middle, long ones keep
/// their ends.
fn smooth(corners: &[Vec2]) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(corners.len());
    for (i, &from) in corners.iter().enumerate() {
        let to = corners[(i + 1) % corners.len()];
        if from.distance(to) <= STEP {
            out.push((from + to) * 0.5);
        } else {
            if out.last() != Some(&from) {
                out.push(from);
            }
            out.push(to);
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// The loop with as few points as it takes to stay as near as [`BESIDE`].
fn simple(corners: &[Vec2]) -> Vec<Vec2> {
    let count = corners.len();
    let first = corners[0];
    let far = |i: &usize| corners[*i].distance_squared(first);
    let Some(opposite) = (0..count).max_by(|a, b| far(a).total_cmp(&far(b))) else {
        return Vec::new();
    };
    let mut kept = vec![false; count];
    (kept[0], kept[opposite]) = (true, true);
    let mut parts = vec![(0, opposite), (opposite, count)];
    while let Some((from, to)) = parts.pop() {
        let (a, b) = (corners[from], corners[to % count]);
        let way = b - a;
        let beside = |i: usize| {
            let along = (corners[i] - a).dot(way) / way.length_squared().max(1e-9);
            corners[i].distance(a + way * along.clamp(0.0, 1.0))
        };
        let most = (from + 1..to)
            .map(|i| (i, beside(i)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, beside)) = most
            && beside > BESIDE
        {
            kept[i] = true;
            parts.extend([(from, i), (i, to)]);
        }
    }
    let kept = corners.iter().zip(kept).filter(|(_, kept)| *kept);
    kept.map(|(corner, _)| *corner).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [usize; 2] = [200, 200];

    /// A texel is 5 units large, the picture begins at -300, 400 and has north up.
    fn uv([x, y]: [f32; 2]) -> [f32; 2] {
        [(x + 300.0) / 1000.0, (400.0 - y) / 1000.0]
    }

    fn picture(is_full: impl Fn(usize, usize) -> bool) -> Vec<bool> {
        let [width, height] = SIZE;
        (0..width * height)
            .map(|i| is_full(i % width, i / width))
            .collect()
    }

    /// The corners of the line, in texels.
    fn corners(is_full: impl Fn(usize, usize) -> bool) -> Vec<Vec2> {
        let edges = Edges::of(SIZE, picture(is_full), uv);
        let mut out: Vec<Vec2> = edges
            .places()
            .map(|at| Vec2::from_array(uv(at.to_array())) * 200.0)
            .map(|at| at.round())
            .collect();
        out.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        out.dedup();
        out
    }

    fn block(x: usize, y: usize) -> bool {
        (20..180).contains(&x) && (40..160).contains(&y)
    }

    const BLOCK: [[f32; 2]; 4] = [[20.0, 40.0], [20.0, 160.0], [180.0, 40.0], [180.0, 160.0]];

    #[test]
    fn the_line_goes_around_the_map() {
        let block_only = BLOCK.map(Vec2::from_array);
        assert_eq!(corners(block), block_only);
        // A yard gets one too.
        let yard = |x: usize, y: usize| (60..90).contains(&x) && (60..100).contains(&y);
        let with_yard = corners(|x, y| block(x, y) && !yard(x, y));
        assert_eq!(with_yard.len(), 8, "{with_yard:?}");
        assert!(with_yard.contains(&Vec2::new(60.0, 100.0)));
        // Two buildings that touch at a corner.
        let two = corners(|x, y| x < 100 && y < 100 || x >= 100 && y >= 100);
        assert_eq!(two.len(), 7, "{two:?}");
    }

    #[test]
    fn slits_and_specks_get_no_line() {
        let block_only = BLOCK.map(Vec2::from_array);
        let slit = |x: usize, _: usize| (70..74).contains(&x);
        let hole = |x: usize, y: usize| (100..105).contains(&x) && (100..105).contains(&y);
        let speck = |x: usize, y: usize| (190..193).contains(&x) && (10..13).contains(&y);
        for (what, line) in [
            ("slit", corners(|x, y| block(x, y) && !slit(x, y))),
            ("hole", corners(|x, y| block(x, y) && !hole(x, y))),
            ("speck", corners(|x, y| block(x, y) || speck(x, y))),
        ] {
            assert_eq!(line, block_only, "{what}");
        }
        // A lane between two buildings is no slit.
        let lane = |x: usize, _: usize| (70..80).contains(&x);
        assert_eq!(corners(|x, y| block(x, y) && !lane(x, y)).len(), 8);
    }

    #[test]
    fn a_slanted_wall_is_one_line() {
        let line = corners(|x, y| y > 20 && x > 20 && x * 3 + y * 5 < 700);
        assert!(line.len() < 9, "{line:?}");
        let on_wall = line.iter().filter(|p| p.x > 22.0 && p.y > 22.0);
        assert!(on_wall.clone().count() < 5);
        for p in on_wall {
            assert!((p.x * 3.0 + p.y * 5.0 - 700.0).abs() < 20.0, "{p}");
        }
    }

    #[test]
    fn strange_pictures_do_not_harm() {
        assert_eq!(corners(|_, _| false), []);
        assert_eq!(
            corners(|_, _| true).len(),
            4,
            "along the end of the picture"
        );
        // Noise in all sizes.
        for part in [2, 7, 13, 97] {
            _ = corners(|x, y| (x * 7919 + y * 104_729) % part == 0);
        }
        assert!(Edges::of([0, 0], Vec::new(), uv).0.is_empty());
        assert!(Edges::of(SIZE, vec![true; 3], uv).0.is_empty());
        for broken in [f32::NAN, 0.0, f32::INFINITY] {
            let uv = |[x, y]: [f32; 2]| [x * broken, y * broken];
            assert!(Edges::of(SIZE, picture(block), uv).0.is_empty());
        }
    }
}
