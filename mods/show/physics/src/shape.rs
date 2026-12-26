//! Where two boxes touch: the axis that keeps them apart best, and up to four points.
//!
//! The interpreter of the plugins pays for each step, and this is asked for every two boxes that come
//! near each other. So the axes are constants that the compiler puts in, and nothing is on the heap.

use glam::{Mat3, Vec3};

/// A box in the world: its middle, its three directions and half its size.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub at: Vec3,
    pub turn: Mat3,
    pub half: Vec3,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Point {
    pub at: Vec3,
    /// How far the boxes are apart here; below 0 they are in each other.
    pub gap: f32,
}

/// The points where `b` touches `a`, and the direction from `a` to `b`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Touch {
    pub normal: Vec3,
    all: [Point; 4],
    count: usize,
}

impl Touch {
    pub fn points(&self) -> &[Point] {
        &self.all[..self.count]
    }
}

/// How much better the edges must be than the sides: points of sides do not jump about.
const EDGE_BIAS: f32 = 0.3;

/// Two boxes as the first one sees them.
struct Pair {
    /// Where the middle of `b` is.
    to: [f32; 3],
    /// How much the directions of `b` (first index) and `a` are the same, and without the sign.
    cos: [[f32; 3]; 3],
    abs: [[f32; 3]; 3],
    ha: [f32; 3],
    hb: [f32; 3],
    near: f32,
}

impl Pair {
    /// How far the boxes are apart along the direction `I` of `a`.
    #[inline(always)]
    fn side_a<const I: usize>(&self) -> f32 {
        let [x, y, z] = [0, 1, 2].map(|j| self.hb[j] * self.abs[j][I]);
        self.to[I].abs() - self.ha[I] - x - y - z
    }

    /// The same along the direction `J` of `b`, and how far its middle is that way.
    #[inline(always)]
    fn side_b<const J: usize>(&self) -> (f32, f32) {
        let [x, y, z] = [0, 1, 2].map(|i| self.ha[i] * self.abs[J][i]);
        let along = [0, 1, 2].map(|i| self.to[i] * self.cos[J][i]);
        let along = along[0] + along[1] + along[2];
        (along.abs() - self.hb[J] - x - y - z, along)
    }

    /// The same along what is square to an edge of each. `best` is the largest gap until now and
    /// where it is; false when they are apart.
    #[inline(always)]
    fn edge<const I: usize, const J: usize>(&self, best: &mut (f32, usize)) -> bool {
        let (i1, i2, j1, j2) = ((I + 1) % 3, (I + 2) % 3, (J + 1) % 3, (J + 2) % 3);
        let (cos, abs) = (&self.cos, &self.abs);
        let square = 1.0 - cos[J][I] * cos[J][I];
        if square < 0.01 {
            return true;
        }
        let along = self.to[i2] * cos[J][i1] - self.to[i1] * cos[J][i2];
        let size = self.ha[i1] * abs[J][i2] + self.ha[i2] * abs[J][i1];
        let gap = along.abs() - size - self.hb[j1] * abs[j2][I] - self.hb[j2] * abs[j1][I];
        // Most edges are far from the best one, which shows without the root.
        if gap < 0.0 && (best.0 >= 0.0 || gap * gap >= best.0 * best.0 * square) {
            return true;
        }
        let gap = gap / square.sqrt();
        if gap > best.0 {
            *best = (gap, I * 3 + J);
        }
        gap <= self.near
    }

    #[inline(always)]
    fn edges(&self, best: &mut (f32, usize)) -> bool {
        self.edge::<0, 0>(best)
            && self.edge::<0, 1>(best)
            && self.edge::<0, 2>(best)
            && self.edge::<1, 0>(best)
            && self.edge::<1, 1>(best)
            && self.edge::<1, 2>(best)
            && self.edge::<2, 0>(best)
            && self.edge::<2, 1>(best)
            && self.edge::<2, 2>(best)
    }
}

/// `None` when the boxes are more than `near` apart.
pub fn touch(a: &Shape, b: &Shape, near: f32) -> Option<Touch> {
    let d = b.at - a.at;
    let cos = [b.turn.x_axis, b.turn.y_axis, b.turn.z_axis];
    let cos = cos.map(|dir| a.turn.transpose() * dir);
    let pair = Pair {
        to: (a.turn.transpose() * d).to_array(),
        abs: cos.map(|dir| dir.abs().to_array()),
        cos: cos.map(|dir| dir.to_array()),
        ha: a.half.to_array(),
        hb: b.half.to_array(),
        near,
    };
    let of_a = [pair.side_a::<0>(), pair.side_a::<1>(), pair.side_a::<2>()];
    if of_a[0] > near || of_a[1] > near || of_a[2] > near {
        return None;
    }
    let of_b = [pair.side_b::<0>(), pair.side_b::<1>(), pair.side_b::<2>()];
    if of_b[0].0 > near || of_b[1].0 > near || of_b[2].0 > near {
        return None;
    }
    let mut side = (of_a[0], 0);
    for (i, gap) in of_a.into_iter().enumerate().skip(1) {
        if gap > side.0 {
            side = (gap, i);
        }
    }
    for (j, (gap, _)) in of_b.iter().enumerate() {
        if *gap > side.0 + 0.1 {
            side = (*gap, 3 + j);
        }
    }
    const NONE: usize = 9;
    let mut edge = (side.0 + EDGE_BIAS, NONE);
    if !pair.edges(&mut edge) {
        return None;
    }
    let touch = match (edge, side.1) {
        ((gap, at), _) if at != NONE => edges(a, b, d, at / 3, at % 3, gap),
        (_, i @ 0..3) => sides(a, b, a.turn.col(i) * pair.to[i].signum(), i, near),
        (_, j) => {
            let normal = b.turn.col(j - 3) * of_b[j - 3].1.signum();
            let mut touch = sides(b, a, -normal, j - 3, near);
            touch.normal = normal;
            touch
        }
    };
    (touch.count > 0).then_some(touch)
}

/// Where the edge `i` of `a` and `j` of `b` cross.
fn edges(a: &Shape, b: &Shape, d: Vec3, i: usize, j: usize, gap: f32) -> Touch {
    let (u, v) = (a.turn.col(i), b.turn.col(j));
    let mut normal = u.cross(v).normalize();
    if normal.dot(d) < 0.0 {
        normal = -normal;
    }
    let corner = |shape: &Shape, skip: usize, toward: Vec3| {
        let others = (0..3).filter(|k| *k != skip);
        others.fold(shape.at, |at, k| {
            let axis = shape.turn.col(k);
            at + axis * shape.half[k] * toward.dot(axis).signum()
        })
    };
    let (p, q) = (corner(a, i, normal), corner(b, j, -normal));
    // Where the two lines come closest.
    let (w, uv) = (q - p, u.dot(v));
    let s = (w.dot(u) - uv * w.dot(v)) / (1.0 - uv * uv);
    let on_a = p + u * s.clamp(-a.half[i], a.half[i]);
    let at = on_a + normal * (gap * 0.5);
    let mut touch = Touch {
        normal,
        count: 1,
        ..Default::default()
    };
    touch.all[0] = Point { at, gap };
    touch
}

/// A polygon: a side with four corners has eight at most after it was cut four times.
struct Polygon {
    at: [Vec3; 8],
    count: usize,
}

impl Polygon {
    fn push(&mut self, p: Vec3) {
        // More than eight only come from rounding.
        if self.count < 8 {
            self.at[self.count] = p;
            self.count += 1;
        }
    }

    /// Keeps the part where the coordinate `SIDE` is between `-limit` and `limit`.
    #[inline(always)]
    fn clip<const SIDE: usize>(&mut self, limit: f32) {
        for sign in [1.0, -1.0] {
            let over = |p: Vec3| sign * p[SIDE] - limit;
            if self.at[..self.count].iter().all(|p| over(*p) <= 0.0) {
                continue;
            }
            let old = std::mem::replace(
                self,
                Self {
                    at: [Vec3::ZERO; 8],
                    count: 0,
                },
            );
            let Some(last) = old.at[..old.count].last() else {
                return;
            };
            let (mut p, mut from) = (*last, over(*last));
            for q in &old.at[..old.count] {
                let to = over(*q);
                if (from <= 0.0) != (to <= 0.0) {
                    self.push(p + (*q - p) * (from / (from - to)));
                }
                if to <= 0.0 {
                    self.push(*q);
                }
                (p, from) = (*q, to);
            }
        }
    }
}

/// The side of `other` that looks at the side `axis` of `base`, cut to the size of that. `normal` goes
/// out of `base`.
fn sides(base: &Shape, other: &Shape, normal: Vec3, axis: usize, near: f32) -> Touch {
    let toward = other.turn.transpose() * normal;
    let k = toward.abs().max_position();
    let (k1, k2) = ((k + 1) % 3, (k + 2) % 3);
    let middle = other.at - other.turn.col(k) * other.half[k] * toward[k].signum();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (au, av) = (base.turn.col(u), base.turn.col(v));
    // Along the side of `base`, and above it.
    let flat = |p: Vec3| Vec3::new(p.dot(au), p.dot(av), p.dot(normal));
    let middle = flat(middle - base.at) - Vec3::Z * base.half[axis];
    let e1 = flat(other.turn.col(k1)) * other.half[k1];
    let e2 = flat(other.turn.col(k2)) * other.half[k2];
    let mut cut = Polygon {
        at: [Vec3::ZERO; 8],
        count: 4,
    };
    cut.at[0] = middle + e1 + e2;
    cut.at[1] = middle - e1 + e2;
    cut.at[2] = middle - e1 - e2;
    cut.at[3] = middle + e1 - e2;
    cut.clip::<0>(base.half[u]);
    cut.clip::<1>(base.half[v]);
    let mut touch = Touch {
        normal,
        ..Default::default()
    };
    let mut keep = |p: Vec3| {
        touch.all[touch.count] = Point {
            at: base.at + au * p.x + av * p.y + normal * (base.half[axis] + p.z * 0.5),
            gap: p.z,
        };
        touch.count += 1;
    };
    let mut low = [Vec3::ZERO; 8];
    let mut count = 0;
    for p in &cut.at[..cut.count] {
        if p.z < near {
            low[count] = *p;
            count += 1;
        }
    }
    let low = &low[..count];
    if count <= 4 {
        low.iter().for_each(|p| keep(*p));
        return touch;
    }
    // The four that are farthest out hold as well as all of them.
    let mut taken = [false; 8];
    for (x, y) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        let mut best = (f32::MIN, 0);
        for (n, p) in low.iter().enumerate() {
            let far = p.x * x + p.y * y;
            if far > best.0 {
                best = (far, n);
            }
        }
        if !std::mem::replace(&mut taken[best.1], true) {
            keep(low[best.1]);
        }
    }
    touch
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_4;

    use super::*;
    use glam::Quat;

    fn cube(at: Vec3, turn: Quat) -> Shape {
        Shape {
            at,
            turn: Mat3::from_quat(turn),
            half: Vec3::splat(16.0),
        }
    }

    #[test]
    fn a_box_on_a_box_has_four_points() {
        let low = cube(Vec3::ZERO, Quat::IDENTITY);
        let high = cube(Vec3::new(4.0, 0.0, 31.5), Quat::IDENTITY);
        let touch = touch(&low, &high, 1.0).unwrap();
        assert!((touch.normal - Vec3::Z).length() < 1e-5);
        assert_eq!(touch.points().len(), 4);
        for p in touch.points() {
            assert!((p.gap + 0.5).abs() < 1e-4, "{p:?}");
            assert!((-12.001..=16.001).contains(&p.at.x), "{p:?}");
        }
    }

    #[test]
    fn a_turned_box_has_eight_corners_of_which_four_stay() {
        let low = cube(Vec3::ZERO, Quat::IDENTITY);
        let high = cube(Vec3::Z * 32.0, Quat::from_rotation_z(0.785));
        let touch = touch(&low, &high, 1.0).unwrap();
        assert_eq!(touch.points().len(), 4);
        let middle = touch.points().iter().map(|p| p.at).sum::<Vec3>() / 4.0;
        assert!((middle - Vec3::Z * 16.0).length() < 2.0, "{middle}");
    }

    #[test]
    fn two_edges_meet_in_one_point() {
        let low = cube(Vec3::ZERO, Quat::from_rotation_x(FRAC_PI_4));
        let up = 2.0 * 16.0 * 2f32.sqrt() - 0.4;
        let high = cube(Vec3::Z * up, Quat::from_rotation_y(FRAC_PI_4));
        let touch = touch(&low, &high, 1.0).unwrap();
        assert_eq!(touch.points().len(), 1);
        assert!((touch.normal - Vec3::Z).length() < 1e-3, "{touch:?}");
        assert!((touch.points()[0].gap + 0.4).abs() < 1e-2, "{touch:?}");
        assert!((touch.points()[0].at - Vec3::Z * up * 0.5).length() < 0.1);
    }

    #[test]
    fn the_direction_is_from_the_first_to_the_second() {
        let turns = [
            Quat::IDENTITY,
            Quat::from_euler(glam::EulerRot::ZYX, 0.4, 0.9, 1.3),
        ];
        for turn in turns {
            for way in [
                Vec3::X,
                -Vec3::X,
                Vec3::Y,
                Vec3::NEG_Z,
                Vec3::new(0.6, 0.8, 0.0),
            ] {
                let (a, b) = (cube(Vec3::ZERO, turn), cube(way * 30.0, Quat::IDENTITY));
                let one = touch(&a, &b, 1.0).unwrap();
                let two = touch(&b, &a, 1.0).unwrap();
                assert!(one.normal.dot(way) > 0.5, "{one:?}");
                assert!(two.normal.dot(way) < -0.5, "{two:?}");
            }
        }
        let far = cube(Vec3::X * 60.0, turns[1]);
        assert!(touch(&cube(Vec3::ZERO, turns[1]), &far, 1.0).is_none());
    }
}
