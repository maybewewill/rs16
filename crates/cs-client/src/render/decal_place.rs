//! Where a decal lies on a face. Retail lays decals in the texture space of the face
//! (`R_DecalNode` and `R_DecalCreate`, hw.dll 0x10248520 and 0x10248170; drawing 0x10249340), so
//! they turn, mirror and stretch with its texture.

use cs_assets::bsp::FaceShape;
use glam::Vec3;

/// A decal on one face, in texels of the face's texture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalPlacement {
    pub corner: [f32; 2],
    pub size: [u32; 2],
    /// Decal pixels per texel, the same for both directions.
    pub scale: f32,
    pub flip: [bool; 2],
}

/// A corner of the clipped decal: position, decal coordinate, texel of the face.
pub type DecalCorner = (Vec3, [f32; 2], [f32; 2]);

/// Half the longer side in whole units: how far a face may be from the decal's centre.
pub fn decal_reach(size: [u32; 2]) -> f32 {
    (size[0].max(size[1]) / 2) as f32
}

impl DecalPlacement {
    /// `None` when the decal misses the face. A player's `spray` is mirrored to be readable.
    pub fn on_face(face: &FaceShape, center: Vec3, size: [u32; 2], spray: bool) -> Option<Self> {
        let info = &face.texinfo;
        let texels = info.s_vec.length();
        if texels == 0.0 {
            return None;
        }
        let axes = [(info.s_vec, info.s_shift), (info.t_vec, info.t_shift)];
        let mut corner = [0.0; 2];
        for i in 0..2 {
            let length = (size[i] as f32 * texels).trunc();
            let from_edge = center.dot(axes[i].0) + axes[i].1 - face.texture_mins[i] - length * 0.5;
            if from_edge <= -length || from_edge > length + face.extents[i] {
                return None;
            }
            corner[i] = face.texture_mins[i] + from_edge;
        }
        let mut flip = [false; 2];
        if spray {
            flip[0] = info.s_vec.cross(face.normal).dot(info.t_vec) < 0.0;
            let up = info.t_vec.cross(face.normal).dot(info.s_vec);
            flip[1] = if flip[0] { -up } else { up } > 0.0;
        }
        Some(Self {
            corner,
            size,
            scale: 1.0 / texels,
            flip,
        })
    }

    /// The outline of the decal on the face; empty when nothing is left.
    pub fn clip(&self, face: &FaceShape) -> Vec<DecalCorner> {
        let mut outline: Vec<DecalCorner> = face
            .verts
            .iter()
            .map(|&(position, st)| {
                let uv = [0, 1].map(|i| {
                    let v = (st[i] - self.corner[i]) * self.scale / self.size[i] as f32;
                    if self.flip[i] { 1.0 - v } else { v }
                });
                (position, uv, st)
            })
            .collect();
        for axis in 0..2 {
            outline = clip_side(&outline, |uv| uv[axis]);
            outline = clip_side(&outline, |uv| 1.0 - uv[axis]);
        }
        outline
    }

    /// How far `other` lies from this decal, in its own pixels: the longer way counts whole, the
    /// other one half. `None` for a decal so large that this one must not replace it.
    pub fn distance(&self, other: &Self) -> Option<f32> {
        if self.size[0] as f32 * 1.5 < other.size[0] as f32 {
            return None;
        }
        let [x, y] = [0, 1].map(|i| {
            let center = |d: &Self| d.corner[i] + (d.size[i] / 2) as f32;
            (center(self) - center(other)).trunc().abs()
        });
        Some((x.max(y) + x.min(y) * 0.5).trunc() * other.scale)
    }
}

/// Keeps the part of the outline where `side` is not negative.
fn clip_side(outline: &[DecalCorner], side: impl Fn(&[f32; 2]) -> f32) -> Vec<DecalCorner> {
    let mut out = Vec::with_capacity(outline.len() + 1);
    for (i, b) in outline.iter().enumerate() {
        let a = &outline[(i + outline.len() - 1) % outline.len()];
        let (from, to) = (side(&a.1), side(&b.1));
        if (from >= 0.0) != (to >= 0.0) {
            let t = from / (from - to);
            let mix = |x: [f32; 2], y: [f32; 2]| [0, 1].map(|i| x[i] + (y[i] - x[i]) * t);
            out.push((a.0.lerp(b.0, t), mix(a.1, b.1), mix(a.2, b.2)));
        }
        if to >= 0.0 {
            out.push(*b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::bsp::TexInfo;

    /// A wall in the plane x = 0 that faces +X, 256 units wide and high.
    fn wall(s_vec: Vec3, t_vec: Vec3) -> FaceShape {
        let texinfo = TexInfo {
            s_vec,
            s_shift: 0.0,
            t_vec,
            t_shift: 0.0,
            miptex: 0,
            flags: 0,
        };
        let verts: Vec<_> = [(0.0, 0.0), (256.0, 0.0), (256.0, 256.0), (0.0, 256.0)]
            .map(|(y, z)| Vec3::new(0.0, y, z))
            .iter()
            .map(|&p| (p, [p.dot(s_vec), p.dot(t_vec)]))
            .collect();
        let low = |i: usize| verts.iter().map(|v| v.1[i]).fold(f32::MAX, f32::min);
        let high = |i: usize| verts.iter().map(|v| v.1[i]).fold(f32::MIN, f32::max);
        FaceShape {
            normal: Vec3::X,
            texinfo,
            texture_mins: [low(0), low(1)],
            extents: [high(0) - low(0), high(1) - low(1)],
            verts,
        }
    }

    fn bounds(outline: &[DecalCorner]) -> (Vec3, Vec3) {
        outline.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), v| {
            (lo.min(v.0), hi.max(v.0))
        })
    }

    #[test]
    fn a_decal_keeps_its_size_along_s_and_stretches_along_t() {
        let center = Vec3::new(0.0, 100.0, 100.0);
        // The snow walls of de_survivor: 3 texels per unit up, 1 across.
        let face = wall(Vec3::Y, -Vec3::Z * 3.0);
        let decal = DecalPlacement::on_face(&face, center, [16, 16], false).unwrap();
        let outline = decal.clip(&face);
        assert_eq!(outline.len(), 4);
        let (lo, hi) = bounds(&outline);
        assert!((hi.y - lo.y - 16.0).abs() < 1e-3);
        assert!((hi.z - lo.z - 16.0 / 3.0).abs() < 1e-3);
        assert!(((lo + hi) * 0.5 - center).length() < 1e-3);

        // The same scale both ways gives the decal's own size, whatever the scale.
        let face = wall(Vec3::Y * 2.0, -Vec3::Z * 2.0);
        let decal = DecalPlacement::on_face(&face, center, [16, 16], false).unwrap();
        let (lo, hi) = bounds(&decal.clip(&face));
        assert!((hi - lo - Vec3::new(0.0, 16.0, 16.0)).length() < 1e-3);
    }

    #[test]
    fn a_decal_ends_at_the_edge_of_the_face() {
        let face = wall(Vec3::Y, -Vec3::Z);
        let center = Vec3::new(0.0, 0.0, 128.0);
        let decal = DecalPlacement::on_face(&face, center, [16, 16], false).unwrap();
        let outline = decal.clip(&face);
        let (lo, hi) = bounds(&outline);
        assert!(lo.y.abs() < 1e-3 && (hi.y - 8.0).abs() < 1e-3);
        assert!(outline.iter().all(|v| v.1[0] >= 0.5 - 1e-3));
        let far = Vec3::new(0.0, -20.0, 128.0);
        let missed = DecalPlacement::on_face(&face, far, [16, 16], false);
        assert!(missed.is_none_or(|d| d.clip(&face).is_empty()));
    }

    #[test]
    fn a_spray_is_readable_on_a_mirrored_texture() {
        let center = Vec3::splat(128.0) * Vec3::new(0.0, 1.0, 1.0);
        for s_vec in [Vec3::Y, -Vec3::Y] {
            for t_vec in [Vec3::Z, -Vec3::Z] {
                let face = wall(s_vec, t_vec);
                let decal = DecalPlacement::on_face(&face, center, [64, 64], true).unwrap();
                let outline = decal.clip(&face);
                // Seen from +X, +Y is to the right: the picture must not be a mirror image.
                let edge = |i: usize| {
                    let (a, b) = (&outline[i], &outline[i + 1]);
                    (b.0 - a.0, [b.1[0] - a.1[0], b.1[1] - a.1[1]])
                };
                let ((p, u), (q, v)) = (edge(0), edge(1));
                let on_wall = p.y * q.z - p.z * q.y;
                let on_picture = u[0] * v[1] - u[1] * v[0];
                assert!(on_wall * on_picture < 0.0, "{s_vec} {t_vec}");
            }
        }
    }

    #[test]
    fn distance_counts_the_longer_way_whole() {
        let at = |x: f32, y: f32, size: u32| DecalPlacement {
            corner: [x, y],
            size: [size; 2],
            scale: 0.5,
            flip: [false; 2],
        };
        assert_eq!(at(0.0, 0.0, 16).distance(&at(10.0, -4.0, 16)), Some(6.0));
        assert_eq!(
            at(0.0, 0.0, 16).distance(&at(0.0, 0.0, 24)),
            Some(4.0 * 1.5 * 0.5)
        );
        assert_eq!(at(0.0, 0.0, 16).distance(&at(0.0, 0.0, 32)), None);
    }
}
