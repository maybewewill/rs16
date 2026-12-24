//! The functions of `pm_math.cpp` that `pm_shared` needs. Ported from ReGameDLL_CS
//! `regamedll/pm_shared/pm_math.cpp` and `pm_math.h`, read 2026-11-22.
//!
//! Float semantics: `real_t` is `float` in the vanilla build, so every value is an `f32`. Where the
//! C source mixes in a `double` literal the expression is computed in `f64` and cast back where C
//! stores it (named at the spot).

use glam::Vec3;

/// `PITCH` / `YAW` / `ROLL` indices of an angle vector.
pub const PITCH: usize = 0;
pub const YAW: usize = 1;
pub const ROLL: usize = 2;

/// `IS_NAN(x)`: the exponent bits are all ones. QUIRK: infinities match too, so the callers reset
/// them to zero as well.
pub fn is_nan(x: f32) -> bool {
    const NANMASK: i32 = 255 << 23;
    (x.to_bits() as i32 & NANMASK) == NANMASK
}

/// The sine and cosine `AngleVectors` takes of an angle in degrees, for the places of the original
/// that turn by one angle in the same arithmetic.
pub fn sin_cos_deg(degrees: f32) -> (f32, f32) {
    const TO_RAD: f64 = std::f64::consts::PI * 2.0 / 360.0;
    let (sin, cos) = f64::from((f64::from(degrees) * TO_RAD) as f32).sin_cos();
    (sin as f32, cos as f32)
}

/// `AngleVectors`: forward, right and up vectors of `angles` (pitch, yaw, roll in degrees).
/// `angle = real_t(angles[i] * (M_PI * 2 / 360))`: the product is a `double`, then cast to `float`;
/// `sin`/`cos` are the `double` functions on that `float`, stored in a `float` (client.dll
/// `0x1005d280`, hw.dll `0x101d8870`); the `float` functions differ from them in the last bit now
/// and then.
pub fn angle_vectors(angles: Vec3) -> (Vec3, Vec3, Vec3) {
    angle_vectors_of(angles.to_array().map(sin_cos_deg))
}

/// [`angle_vectors`] from the sines and cosines of pitch, yaw and roll, for many that share some.
#[allow(clippy::neg_multiply)] // `-1 * x` is kept as in the source
pub fn angle_vectors_of(sines: [(f32, f32); 3]) -> (Vec3, Vec3, Vec3) {
    let [(sp, cp), (sy, cy), (sr, cr)] = sines;

    let forward = Vec3::new(cp * cy, cp * sy, -sp);
    let right = Vec3::new(
        -1.0 * sr * sp * cy + -1.0 * cr * -sy,
        -1.0 * sr * sp * sy + -1.0 * cr * cy,
        -1.0 * sr * cp,
    );
    let up = Vec3::new(cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp);
    (forward, right, up)
}

/// `DotProduct` / `_DotProduct`: `v1[0]*v2[0] + v1[1]*v2[1] + v1[2]*v2[2]` in `float`.
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `CrossProduct`.
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )
}

/// `Length`: accumulates `v[i] * v[i]` in a `real_t` starting at zero, then the square root.
#[allow(clippy::needless_range_loop)]
pub fn length(v: Vec3) -> f32 {
    let mut len = 0.0f32;
    for i in 0..3 {
        len += v[i] * v[i];
    }
    len.sqrt()
}

/// `VectorNormalize`: scales `v` in place by `ilength = 1.0 / length` (a `double` quotient stored in
/// a `real_t`) and returns the length. A zero-length vector is left untouched.
pub fn vector_normalize(v: &mut Vec3) -> f32 {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len != 0.0 {
        let ilength = (1.0f64 / f64::from(len)) as f32;
        v[0] *= ilength;
        v[1] *= ilength;
        v[2] *= ilength;
    }
    len
}

/// `VectorMA(veca, scale, vecb, vecc)`: `veca + scale * vecb`.
pub fn vector_ma(a: Vec3, scale: f32, b: Vec3) -> Vec3 {
    Vec3::new(
        a[0] + scale * b[0],
        a[1] + scale * b[1],
        a[2] + scale * b[2],
    )
}

/// `VectorScale(in, scale, out)`: `scale * in`.
pub fn vector_scale(v: Vec3, scale: f32) -> Vec3 {
    Vec3::new(scale * v[0], scale * v[1], scale * v[2])
}

/// `VectorAdd`.
pub fn vector_add(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a[0] + b[0], a[1] + b[1], a[2] + b[2])
}

/// `VectorSubtract`.
pub fn vector_subtract(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}

/// `VectorCompare`: exact component equality.
pub fn vector_compare(a: Vec3, b: Vec3) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angle_vectors_of_zero_are_the_axes() {
        let (f, r, u) = angle_vectors(Vec3::ZERO);
        assert_eq!(f, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(r, Vec3::new(0.0, -1.0, 0.0));
        assert_eq!(u, Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn angle_vectors_yaw_90_looks_along_y() {
        let (f, r, _) = angle_vectors(Vec3::new(0.0, 90.0, 0.0));
        assert!((f - Vec3::new(0.0, 1.0, 0.0)).abs().max_element() < 1e-6);
        assert!((r - Vec3::new(1.0, 0.0, 0.0)).abs().max_element() < 1e-6);
    }

    /// Two of the 100,000 random angles hw.dll and client.dll were run on in an emulator, whose
    /// answers the `float` functions miss.
    #[test]
    fn angle_vectors_have_the_bits_of_the_original() {
        for (angles, want) in [
            (
                [0xc0c3a83e, 0x4034a9b6, 0x00000000],
                [
                    0x3f7e3c1f, 0x3d4892c3, 0x3dda22fa, 0x3d49b886, 0xbf7fb07a, 0x80000000,
                    0xbdd9df37, 0xbbabe2b2, 0x3f7e8b31,
                ],
            ),
            (
                [0x41546100, 0x4303f301, 0x00000000],
                [
                    0xbf268e96, 0x3f394f6b, 0xbe6b1cf8, 0x3f3e6594, 0x3f2b20f8, 0x80000000,
                    0xbe1d2aa1, 0x3e2edcca, 0x3f79292b,
                ],
            ),
        ] {
            let (f, r, u) = angle_vectors(Vec3::from_array(angles.map(f32::from_bits)));
            let got: Vec<u32> = [f, r, u]
                .iter()
                .flat_map(|v| v.to_array())
                .map(f32::to_bits)
                .collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn nan_mask_matches_nan_and_infinity_only() {
        assert!(is_nan(f32::NAN));
        assert!(is_nan(f32::INFINITY));
        assert!(is_nan(f32::NEG_INFINITY));
        assert!(!is_nan(1e30));
        assert!(!is_nan(0.0));
    }

    #[test]
    fn normalize_returns_length_and_leaves_zero_alone() {
        let mut v = Vec3::new(3.0, 4.0, 0.0);
        assert_eq!(vector_normalize(&mut v), 5.0);
        assert!((v.length() - 1.0).abs() < 1e-6);
        let mut z = Vec3::ZERO;
        assert_eq!(vector_normalize(&mut z), 0.0);
        assert_eq!(z, Vec3::ZERO);
    }
}
