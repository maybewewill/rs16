//! C6 fix-round-2 regression test for GAP-224:
//! Tests the real production `side_quad()` vertex/UV builder in `skybox.rs`
//! (NOT the duplicate `goldsrc_sky_face_quads()` helper).

use super::*;
use cs_assets::scheme::{RgbaImageData, SkyboxTextures};
use cs_vfs::{Vfs, VfsConfig};
use glam::Vec3;

fn open_retail_vfs() -> Option<Vfs> {
    if let Ok(vfs) = Vfs::discover(None, VfsConfig::default()) {
        return Some(vfs);
    }
    if std::env::var("CS16_REQUIRE_RETAIL").as_deref() == Ok("1") {
        panic!(
            "CS16_REQUIRE_RETAIL=1 set but Half-Life/cstrike retail assets could not be discovered"
        );
    }
    eprintln!("skipping retail check: Half-Life/cstrike retail assets not discovered");
    None
}

/// All six whole sides of a box with corners at +-100.
fn whole_box() -> Vec<SkyVertex> {
    (0..6)
        .flat_map(|side| {
            side_quad(
                side,
                &SideBounds::FULL,
                SIDE_AXES[side],
                100.0 / 0.577_35,
            )
            .expect("a whole side the view looks at")
        })
        .map(|v| SkyVertex {
            position: v.position.map(f32::round),
            // The corners stay half a texel of a 256 picture inside.
            uv: v.uv.map(|c| {
                assert!((c - c.round()).abs() <= 1.0 / 512.0 + 1e-6, "corner at {c}");
                c.round()
            }),
        })
        .collect()
}

/// Extract `(tl, tr, br, bl)` positions directly from a 6-vertex face slice emitted by
/// `side_quad()` using each vertex's actual `uv` coordinates.
fn extract_face_quad_from_cube_verts(face_verts: &[SkyVertex]) -> [[f32; 3]; 4] {
    assert_eq!(face_verts.len(), 6);
    let find_uv = |u: f32, v: f32| -> [f32; 3] {
        face_verts
            .iter()
            .find(|vert| (vert.uv[0] - u).abs() < 1e-6 && (vert.uv[1] - v).abs() < 1e-6)
            .unwrap_or_else(|| panic!("missing UV ({u}, {v}) in side_quad face"))
            .position
    };
    let tl = find_uv(0.0, 0.0);
    let tr = find_uv(1.0, 0.0);
    let br = find_uv(1.0, 1.0);
    let bl = find_uv(0.0, 1.0);
    // Verify the 2 triangles use exact corners (tl, bl, br) and (tl, br, tr).
    assert_eq!(face_verts[0].position, tl);
    assert_eq!(face_verts[1].position, bl);
    assert_eq!(face_verts[2].position, br);
    assert_eq!(face_verts[3].position, tl);
    assert_eq!(face_verts[4].position, br);
    assert_eq!(face_verts[5].position, tr);
    [tl, tr, br, bl]
}

fn seam_mse(faces: &[RgbaImageData; 6], quads: &[[[f32; 3]; 4]; 6], cap_idx: usize) -> f64 {
    let edge_verts = |q: [[f32; 3]; 4], e: usize| [q[e], q[(e + 1) % 4]];
    let sample_edge = |img: &[u8], w: usize, h: usize, edge: usize, t: f32| -> [f32; 3] {
        let max_x = (w - 1) as f32;
        let max_y = (h - 1) as f32;
        let (u, v) = match edge {
            0 => (t, 0.0),
            1 => (1.0, t),
            2 => (1.0 - t, 1.0),
            _ => (0.0, 1.0 - t),
        };
        let px = (u * max_x).round() as usize;
        let py = (v * max_y).round() as usize;
        let off = (py * w + px) * 4;
        [
            f32::from(img[off]),
            f32::from(img[off + 1]),
            f32::from(img[off + 2]),
        ]
    };

    let cap = &faces[cap_idx];
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for (side_idx, side) in faces.iter().enumerate().take(4) {
        for ce in 0..4 {
            let [ca, cb] = edge_verts(quads[cap_idx], ce);
            for se in 0..4 {
                let [sa, sb] = edge_verts(quads[side_idx], se);
                let same = ca == sa && cb == sb;
                let rev = ca == sb && cb == sa;
                if !same && !rev {
                    continue;
                }
                for k in 0..16 {
                    let t = k as f32 / 15.0;
                    let ts = if same { t } else { 1.0 - t };
                    let c0 = sample_edge(&cap.rgba, cap.width as usize, cap.height as usize, ce, t);
                    let c1 = sample_edge(
                        &side.rgba,
                        side.width as usize,
                        side.height as usize,
                        se,
                        ts,
                    );
                    for ch in 0..3 {
                        let d = f64::from(c0[ch] - c1[ch]);
                        sum += d * d;
                    }
                    n += 3;
                }
            }
        }
    }
    assert!(n > 0, "cap {cap_idx} must match all 4 side edges");
    sum / (n as f64)
}

#[test]
fn gap_224_sky_box_up_and_dn_uv_seams_align_with_sides() {
    let verts = whole_box();
    assert_eq!(verts.len(), 36, "skybox cube must have 6 faces * 6 verts");

    let quads: [[[f32; 3]; 4]; 6] =
        std::array::from_fn(|fi| extract_face_quad_from_cube_verts(&verts[fi * 6..(fi + 1) * 6]));

    // Directly pin `up` (+Z) and `dn` (-Z) UV corner mapping on `side_quad()`:
    // `up` (face 4): TL=(-s, s, s), TR=(-s, -s, s), BR=(s, -s, s), BL=(s, s, s) (90 deg CCW).
    // `dn` (face 5): TL=(s, s, -s), TR=(s, -s, -s), BR=(-s, -s, -s), BL=(-s, s, -s) (90 deg CW).
    let s = 100.0f32;
    assert_eq!(
        quads[4],
        [[-s, s, s], [-s, -s, s], [s, -s, s], [s, s, s]],
        "side_quad up (+Z) UV corners must match GoldSrc 90 deg CCW orientation"
    );
    assert_eq!(
        quads[5],
        [[s, s, -s], [s, -s, -s], [-s, -s, -s], [-s, s, -s]],
        "side_quad dn (-Z) UV corners must match GoldSrc 90 deg CW orientation"
    );

    // Synthetic continuous 3D skybox cube projected onto `side_quad()`'s own UVs.
    let w = 16usize;
    let h = 16usize;
    let synth: [RgbaImageData; 6] = std::array::from_fn(|fi| {
        let q = quads[fi];
        let mut rgba = vec![0u8; w * h * 4];
        for py in 0..h {
            let v = py as f32 / (h - 1) as f32;
            for px in 0..w {
                let u = px as f32 / (w - 1) as f32;
                let top = Vec3::from(q[0]).lerp(Vec3::from(q[1]), u);
                let bot = Vec3::from(q[3]).lerp(Vec3::from(q[2]), u);
                let p = top.lerp(bot, v).normalize();
                let off = (py * w + px) * 4;
                rgba[off] = ((p.x * 0.5 + 0.5) * 255.0).round() as u8;
                rgba[off + 1] = ((p.y * 0.5 + 0.5) * 255.0).round() as u8;
                rgba[off + 2] = ((p.z * 0.5 + 0.5) * 255.0).round() as u8;
                rgba[off + 3] = 255;
            }
        }
        RgbaImageData {
            width: w as u32,
            height: h as u32,
            rgba,
        }
    });

    let mut unrotated = quads;
    unrotated[4] = [[-s, -s, s], [s, -s, s], [s, s, s], [-s, s, s]];
    unrotated[5] = [[-s, s, -s], [s, s, -s], [s, -s, -s], [-s, -s, -s]];

    assert!(seam_mse(&synth, &quads, 4) < 2.0);
    assert!(seam_mse(&synth, &quads, 5) < 2.0);
    assert!(seam_mse(&synth, &unrotated, 4) > 500.0);
    assert!(seam_mse(&synth, &unrotated, 5) > 500.0);

    // Retail skybox seam verification directly against `side_quad()` vertices.
    if let Some(vfs) = open_retail_vfs() {
        for (name, max_up, max_dn) in [("office", 25.0, 25.0), ("desert", 30.0, 150.0)] {
            let sky = SkyboxTextures::load(&vfs, name);
            let up_mse = seam_mse(&sky.faces, &quads, 4);
            let dn_mse = seam_mse(&sky.faces, &quads, 5);
            let bad_up = seam_mse(&sky.faces, &unrotated, 4);
            let bad_dn = seam_mse(&sky.faces, &unrotated, 5);
            assert!(
                up_mse < max_up && up_mse < bad_up * 0.25,
                "{name} side_quad up seam MSE={up_mse:.2} (unrotated={bad_up:.2})"
            );
            assert!(
                dn_mse < max_dn && dn_mse < bad_dn * 0.25,
                "{name} side_quad dn seam MSE={dn_mse:.2} (unrotated={bad_dn:.2})"
            );
        }
    }
}

fn side(side: usize, min: [f32; 2], max: [f32; 2], forward: Vec3) -> Option<[SkyVertex; 6]> {
    let bounds = SideBounds {
        min: min.into(),
        max: max.into(),
    };
    side_quad(side, &bounds, forward, 4096.0)
}

/// `0x102510f0`: the box is 0.57735 * zmax from the eye and ends where the sky surfaces end.
#[test]
fn a_side_is_drawn_only_as_far_as_the_sky_is_seen() {
    let quad = side(0, [0.25, 0.0], [0.5, 0.75], Vec3::X).expect("visible");
    let half = 4096.0 * 0.577_35;
    let (tl, br) = (quad[0], quad[2]);
    let near = |a: [f32; 3], b: [f32; 3]| (Vec3::from(a) - Vec3::from(b)).length() < 0.01;
    assert!(near(tl.position, [half, 0.5 * half, half]), "{tl:?}");
    assert!(near(br.position, [half, 0.0, -0.5 * half]), "{br:?}");
    assert!((tl.uv[0] - 0.25).abs() < 1e-6 && (tl.uv[1] - 1.0 / 512.0).abs() < 1e-6);
    assert!((br.uv[0] - 0.5).abs() < 1e-6 && (br.uv[1] - 0.75).abs() < 1e-6);
}

/// `0x102513c0`: no sky surface, no sky; and a side more than 107 degrees off the view is skipped.
#[test]
fn a_side_without_sky_or_behind_the_view_is_not_drawn() {
    assert!(side_quad(0, &SideBounds::EMPTY, Vec3::X, 4096.0).is_none());
    assert!(
        side(0, [0.5, 0.0], [0.5, 1.0], Vec3::X).is_none(),
        "no width"
    );
    let off = |degrees: f32| {
        let a = degrees.to_radians();
        side(0, [0.0; 2], [1.0; 2], Vec3::new(a.cos(), a.sin(), 0.0)).is_some()
    };
    assert!(off(107.0) && !off(107.1) && !off(180.0));
}
