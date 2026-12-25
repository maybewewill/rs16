//! The signs of the radar as one mesh of triangles with soft edges. A shape of its own for each
//! would cost a list or two for every dot and ring in every picture.

use egui::epaint::Mesh;
use egui::{Color32, Pos2, Shape, Vec2};

/// Half the width of a soft edge in pixels.
const SOFT: f32 = 0.5;

/// Signs made of strokes, in a box of 1 by 1 with the origin in its middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Letter {
    A,
    B,
    G,
    O,
    P,
    Y,
    Question,
}

type Strokes = &'static [(bool, &'static [(f32, f32)])];

impl Letter {
    /// Each stroke with whether it is closed.
    fn strokes(self) -> Strokes {
        const BOWL: [(f32, f32); 6] = [
            (-0.27, 0.5),
            (-0.27, -0.5),
            (0.14, -0.5),
            (0.3, -0.34),
            (0.3, -0.12),
            (0.14, 0.04),
        ];
        match self {
            Self::A => &[
                (false, &[(-0.34, 0.5), (0.0, -0.5), (0.34, 0.5)]),
                (false, &[(-0.2, 0.2), (0.2, 0.2)]),
            ],
            Self::B => &[
                (
                    true,
                    &[
                        (-0.3, -0.5),
                        (0.12, -0.5),
                        (0.28, -0.37),
                        (0.28, -0.13),
                        (0.16, 0.0),
                        (0.3, 0.13),
                        (0.3, 0.37),
                        (0.14, 0.5),
                        (-0.3, 0.5),
                    ],
                ),
                (false, &[(-0.3, 0.0), (0.16, 0.0)]),
            ],
            Self::G => &[(
                false,
                &[
                    (0.3, -0.32),
                    (0.14, -0.5),
                    (-0.14, -0.5),
                    (-0.32, -0.3),
                    (-0.32, 0.3),
                    (-0.14, 0.5),
                    (0.14, 0.5),
                    (0.32, 0.32),
                    (0.32, 0.04),
                    (0.04, 0.04),
                ],
            )],
            Self::O => &[(
                true,
                &[
                    (0.14, -0.5),
                    (-0.14, -0.5),
                    (-0.32, -0.3),
                    (-0.32, 0.3),
                    (-0.14, 0.5),
                    (0.14, 0.5),
                    (0.32, 0.3),
                    (0.32, -0.3),
                ],
            )],
            Self::P => &[(false, &BOWL), (false, &[(-0.27, 0.04), (0.14, 0.04)])],
            Self::Y => &[
                (false, &[(-0.34, -0.5), (0.0, 0.02), (0.34, -0.5)]),
                (false, &[(0.0, 0.02), (0.0, 0.5)]),
            ],
            Self::Question => &[
                (
                    false,
                    &[
                        (-0.28, -0.26),
                        (-0.24, -0.4),
                        (-0.1, -0.5),
                        (0.1, -0.5),
                        (0.26, -0.38),
                        (0.26, -0.18),
                        (0.02, 0.04),
                        (0.0, 0.22),
                    ],
                ),
                (false, &[(0.0, 0.38), (0.0, 0.52)]),
            ],
        }
    }
}

/// `count` directions around a circle, clockwise on the screen from the right.
pub(super) fn around(count: usize) -> impl FnMut(usize) -> Vec2 {
    let (sin, cos) = (std::f32::consts::TAU / count as f32).sin_cos();
    let mut next = Vec2::new(1.0, 0.0);
    move |_| {
        let now = next;
        next = Vec2::new(now.x * cos - now.y * sin, now.x * sin + now.y * cos);
        now
    }
}

/// As many corners as a circle needs to look round.
pub(super) fn corners(radius: f32) -> usize {
    (radius.max(0.0).sqrt() * 6.5).clamp(12.0, 160.0) as usize
}

pub(super) struct Ink(Mesh);

impl Ink {
    pub fn new() -> Self {
        let mut mesh = Mesh::default();
        // Room for a full team, a ring and the rim.
        mesh.reserve_vertices(2_000);
        mesh.reserve_triangles(3_200);
        Self(mesh)
    }

    pub fn into_shape(self) -> Shape {
        Shape::mesh(self.0)
    }

    fn corner(&mut self, at: Pos2, color: Color32) -> u32 {
        let index = self.0.vertices.len() as u32;
        self.0.colored_vertex(at, color);
        index
    }

    /// Joins two rows of corners, each `N` long.
    fn join<const N: u32>(&mut self, a: u32, b: u32) {
        for i in 0..N - 1 {
            self.0.add_triangle(a + i, a + i + 1, b + i);
            self.0.add_triangle(a + i + 1, b + i + 1, b + i);
        }
    }

    /// A triangle with a colour in each corner and hard edges.
    pub fn fan(&mut self, middle: (Pos2, Color32)) -> Fan<'_> {
        let from = self.corner(middle.0, middle.1);
        Fan {
            ink: self,
            from,
            last: None,
        }
    }

    /// A line. `point` says for each of the `count` points where it is, the way to its outer side
    /// (one pixel long, more in a bend); `None` interrupts the line.
    pub fn line(
        &mut self,
        count: usize,
        closed: bool,
        width: f32,
        color: Color32,
        mut point: impl FnMut(usize) -> Option<(Pos2, Vec2)>,
    ) {
        let (inner, outer) = ((width * 0.5 - SOFT).max(0.0), width * 0.5 + SOFT);
        let color = color.gamma_multiply(width.min(1.0));
        let (mut first, mut last) = (None, None);
        for i in 0..count {
            let row = point(i).map(|(at, out)| {
                let row = self.corner(at + out * outer, Color32::TRANSPARENT);
                self.corner(at + out * inner, color);
                self.corner(at - out * inner, color);
                self.corner(at - out * outer, Color32::TRANSPARENT);
                row
            });
            if let (Some(a), Some(b)) = (last, row) {
                self.join::<4>(a, b);
            }
            last = row;
            if i == 0 {
                first = row;
            }
        }
        if closed && let (Some(a), Some(b)) = (last, first) {
            self.join::<4>(a, b);
        }
    }

    pub fn segment(&mut self, from: Pos2, to: Pos2, width: f32, color: Color32) {
        let out = (to - from).normalized().rot90();
        self.line(2, false, width, color, |i| Some(([from, to][i], out)));
    }

    /// A line through `points` with sharp bends.
    pub fn path(&mut self, points: &[Pos2], closed: bool, width: f32, color: Color32) {
        let count = points.len();
        self.line(count, closed, width, color, |i| {
            let before = if i > 0 { i - 1 } else { count - 1 };
            let after = (i + 1) % count;
            let way = |from: usize, to: usize| (points[to] - points[from]).normalized();
            let (a, b) = (way(before, i), way(i, after));
            let out = match (closed, i) {
                (false, 0) => b.rot90(),
                (false, i) if i + 1 == count => a.rot90(),
                _ => bend(a, b),
            };
            Some((points[i], out))
        });
    }

    /// An area without dents, `grow` pixels larger on every side.
    pub fn area(&mut self, points: &[Pos2], grow: f32, color: Color32) {
        let count = points.len();
        let turns: f32 = (0..count)
            .map(|i| {
                let (p, q) = (points[i].to_vec2(), points[(i + 1) % count].to_vec2());
                p.x * q.y - p.y * q.x
            })
            .sum();
        let side = turns.signum();
        let start = self.0.vertices.len() as u32;
        for i in 0..count {
            let way = |from: usize, to: usize| (points[to] - points[from]).normalized();
            let before = if i > 0 { i - 1 } else { count - 1 };
            let out = bend(way(before, i), way(i, (i + 1) % count)) * side;
            self.corner(points[i] + out * (grow - SOFT), color);
            self.corner(points[i] + out * (grow + SOFT), Color32::TRANSPARENT);
        }
        self.finish_area(start, count as u32);
    }

    pub fn disc(&mut self, at: Pos2, radius: f32, color: Color32) {
        let count = corners(radius);
        let start = self.0.vertices.len() as u32;
        let mut turn = around(count);
        for i in 0..count {
            let out = turn(i);
            self.corner(at + out * (radius - SOFT).max(0.0), color);
            self.corner(at + out * (radius + SOFT), Color32::TRANSPARENT);
        }
        self.finish_area(start, count as u32);
    }

    /// `count` corners inside from `start` on, each followed by the one outside.
    fn finish_area(&mut self, start: u32, count: u32) {
        for i in 0..count {
            let (a, b) = (start + 2 * i, start + 2 * ((i + 1) % count));
            self.join::<2>(a, b);
            if i > 0 && i + 1 < count {
                self.0.add_triangle(start, a, b);
            }
        }
    }

    pub fn ring(&mut self, at: Pos2, radius: f32, width: f32, color: Color32) {
        let count = corners(radius);
        let mut turn = around(count);
        self.line(count, true, width, color, |i| {
            let out = turn(i);
            Some((at + out * radius, out))
        });
    }

    /// A shape that is the same on both sides of the line from `at` along `ahead`: for some places
    /// on that line half its width there and how much of the colour it has.
    pub fn spindle(&mut self, at: Pos2, ahead: Vec2, rows: &[(f32, f32, f32)], color: Color32) {
        let side = ahead.rot90();
        let mut last = None;
        for &(along, half, part) in rows {
            let on = at + ahead * along;
            let full = color.gamma_multiply(part * (half / SOFT).min(1.0));
            let (inner, outer) = ((half - SOFT).max(0.0), half + SOFT);
            let row = self.corner(on - side * outer, Color32::TRANSPARENT);
            self.corner(on - side * inner, full);
            self.corner(on + side * inner, full);
            self.corner(on + side * outer, Color32::TRANSPARENT);
            if let Some(last) = last {
                self.join::<4>(last, row);
            }
            last = Some(row);
        }
    }

    /// `height` is that of the letter without the width of its strokes.
    pub fn letter(&mut self, letter: Letter, at: Pos2, height: f32, width: f32, color: Color32) {
        let mut points = [Pos2::ZERO; 12];
        for (closed, stroke) in letter.strokes() {
            for (to, (x, y)) in points.iter_mut().zip(*stroke) {
                *to = at + Vec2::new(*x, *y) * height;
            }
            self.path(&points[..stroke.len()], *closed, width, color);
        }
    }
}

/// Triangles around one corner.
pub(super) struct Fan<'a> {
    ink: &'a mut Ink,
    from: u32,
    last: Option<[u32; 2]>,
}

impl Fan<'_> {
    /// The next ray: a corner on the way and one at its end.
    pub fn ray(&mut self, near: (Pos2, Color32), far: (Pos2, Color32)) {
        let ray = [
            self.ink.corner(near.0, near.1),
            self.ink.corner(far.0, far.1),
        ];
        if let Some([a, b]) = self.last {
            self.ink.0.add_triangle(self.from, a, ray[0]);
            self.ink.0.add_triangle(a, b, ray[0]);
            self.ink.0.add_triangle(b, ray[1], ray[0]);
        }
        self.last = Some(ray);
    }
}

/// The way out of a corner between two directions, as long as both sides keep their width.
fn bend(a: Vec2, b: Vec2) -> Vec2 {
    let (a, b) = (a.rot90(), b.rot90());
    let sum = a + b;
    let out = sum / (1.0 + a.dot(b)).max(0.2);
    // A very sharp corner is cut.
    if out.length() > 3.0 {
        out.normalized() * 3.0
    } else {
        out
    }
}
