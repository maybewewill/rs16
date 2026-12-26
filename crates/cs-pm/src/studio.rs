//! The pose of a studio model, and its hitboxes as hulls: for the traces of the engine
//! (`cs-engine`'s `studio.rs`, which names the sources) and for the player movement, which meets
//! the hitboxes of a model with the flag `STUDIO_TRACE_HITBOX` instead of the box around it.
//! Server and client run the same code here, so a player stands on a tilted crate without a shake.

use std::sync::Arc;

use cs_assets::bsp::Plane;
use cs_assets::mdl::{PoseGroup, RawBone, STUDIO_TRACE_HITBOX};
use glam::Vec3;

pub use cs_assets::mdl::StudioPoseData;

use crate::collision::{BoxHull, in_world};

/// A pose: 3x4 matrices, `[row][column]`, as `bonetransform` is.
pub type Mat34 = [[f32; 4]; 3];

const STUDIO_MOUTH: i32 = 4;
const STUDIO_X: i32 = 0x0001;
const STUDIO_Y: i32 = 0x0002;
const STUDIO_Z: i32 = 0x0004;
pub const STUDIO_XR: i32 = 0x0008;
pub const STUDIO_YR: i32 = 0x0010;
pub const STUDIO_ZR: i32 = 0x0020;
const STUDIO_TYPES: i32 = 0x7FFF;
const STUDIO_RLOOP: i32 = 0x8000;
/// `plane->type` of a studio plane: not axial.
pub const PLANE_NOT_AXIAL: i32 = 5;

/// The part of a player's `CBasePlayer` object that the retail mp.dll's `Server_GetBlendingInterface`
/// pose (`SV_StudioSetupBones`) reads, next to the entity variables: the 3x3 blend weights of a
/// nine-blend sequence, the sequence of the legs and the way they face. The game writes it
/// whenever it changes (the end of `PostThink`'s `StudioProcessGait`); the engine keeps it with
/// the edict so the hitbox pose of a player follows the game's own state, as the retail game
/// reads it from the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerStudioState {
    /// `m_flYaw`: the blend along the first axis (columns) of a nine-blend sequence, 0..=255.
    pub blend_x: f32,
    /// `m_flPitch`: the blend along the second axis (rows), 0..=255.
    pub blend_y: f32,
    /// `m_iGaitsequence`: the sequence whose lower body is put on the pose.
    pub gait_sequence: i32,
    /// `m_flGaityaw`: the yaw the pose is turned to (the body's yaw is the legs' one).
    pub gait_yaw: f32,
}

impl PlayerStudioState {
    /// What the retail game answers for an entity that is not a player: no blend, the gait
    /// sequence 1, and yaw 0.
    pub const NON_PLAYER: Self = Self {
        blend_x: 0.0,
        blend_y: 0.0,
        gait_sequence: 1,
        gait_yaw: 0.0,
    };

    /// The yaw the pose of an entity is turned to.
    pub fn yaw(self) -> f32 {
        if self.gait_yaw < 0.0 {
            self.gait_yaw + 360.0
        } else {
            self.gait_yaw
        }
    }
}

impl Default for PlayerStudioState {
    /// The zeroed memory of a freshly allocated `CBasePlayer`.
    fn default() -> Self {
        Self {
            blend_x: 0.0,
            blend_y: 0.0,
            gait_sequence: 0,
            gait_yaw: 0.0,
        }
    }
}

/// The rotations and positions of every bone of one animation (a blend of a sequence).
#[derive(Default)]
struct BoneSet {
    q: Vec<[f32; 4]>,
    pos: Vec<[f32; 3]>,
}

/// The transforms of the bones, and the room that working them out needs.
#[derive(Default)]
pub struct Bones {
    sets: [BoneSet; 4],
    pub transforms: Vec<Mat34>,
}

/// `AngleMatrix`. Mind the source's names: its `sy`/`cy` come from the roll, `sp`/`cp` from
/// the yaw and `sr`/`cr` from the pitch.
fn angle_matrix(angles: Vec3, origin: Vec3) -> Mat34 {
    let sc = |degrees: f32| {
        let angle = (f64::from(degrees) * (std::f64::consts::PI * 2.0 / 360.0)) as f32;
        let angle = f64::from(angle);
        (angle.sin() as f32, angle.cos() as f32)
    };
    let (sy, cy) = sc(angles.z);
    let (sp, cp) = sc(angles.y);
    let (sr, cr) = sc(angles.x);
    [
        [
            cr * cp,
            sy * sr * cp - cy * sp,
            cy * sr * cp + sy * sp,
            origin.x,
        ],
        [
            cr * sp,
            sy * sr * sp + cy * cp,
            cy * sr * sp - sy * cp,
            origin.y,
        ],
        [-sr, sy * cr, cy * cr, origin.z],
    ]
}

/// `R_ConcatTransforms`.
fn concat_transforms(a: &Mat34, b: &Mat34) -> Mat34 {
    let mut out = [[0.0f32; 4]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
        out[r][3] = a[r][0] * b[0][3] + a[r][1] * b[1][3] + a[r][2] * b[2][3] + a[r][3];
    }
    out
}

/// `AngleQuaternion`; the sines are taken in double and stored as floats, as `sin(float)` of
/// the original does (assumption: its `sin` is the double one).
fn angle_quaternion(angles: [f32; 3]) -> [f32; 4] {
    let sc = |a: f32| {
        let angle = f64::from(a * 0.5);
        (angle.sin() as f32, angle.cos() as f32)
    };
    let (sy, cy) = sc(angles[2]);
    let (sp, cp) = sc(angles[1]);
    let (sr, cr) = sc(angles[0]);
    [
        sr * cp * cy - cr * sp * sy,
        cr * sp * cy + sr * cp * sy,
        cr * cp * sy - sr * sp * cy,
        cr * cp * cy + sr * sp * sy,
    ]
}

/// `QuaternionSlerp`. The source flips `q` in place when it is the far one; `q` is not used
/// after, so the flip stays local here.
fn quaternion_slerp(p: [f32; 4], q: [f32; 4], t: f32) -> [f32; 4] {
    let mut q = q;
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for i in 0..4 {
        a += (p[i] - q[i]) * (p[i] - q[i]);
        b += (p[i] + q[i]) * (p[i] + q[i]);
    }
    if a > b {
        for v in &mut q {
            *v = -*v;
        }
    }
    let cosom = p[0] * q[0] + p[1] * q[1] + p[2] * q[2] + p[3] * q[3];
    let mut qt = [0.0f32; 4];
    if (1.0 + f64::from(cosom)) > 0.000001 {
        let (sclp, sclq);
        if (1.0 - f64::from(cosom)) > 0.000001 {
            let omega = f64::from(cosom).acos() as f32;
            let sinom = f64::from(omega).sin() as f32;
            sclp = (((1.0 - f64::from(t)) * f64::from(omega)).sin() / f64::from(sinom)) as f32;
            sclq = ((f64::from(t) * f64::from(omega)).sin() / f64::from(sinom)) as f32;
        } else {
            sclp = 1.0 - t;
            sclq = t;
        }
        for i in 0..4 {
            qt[i] = sclp * p[i] + sclq * q[i];
        }
    } else {
        // The source's quirk: qt[3] keeps p[2] and is not blended.
        qt[0] = -p[1];
        qt[1] = p[0];
        qt[2] = -p[3];
        qt[3] = p[2];
        let sclp = ((1.0 - f64::from(t)) * 0.5 * std::f64::consts::PI).sin() as f32;
        let sclq = (f64::from(t) * 0.5 * std::f64::consts::PI).sin() as f32;
        for i in 0..3 {
            qt[i] = sclp * p[i] + sclq * qt[i];
        }
    }
    qt
}

/// `QuaternionMatrix` (the rotation part of a bone matrix).
fn quaternion_matrix(q: [f32; 4]) -> Mat34 {
    [
        [
            1.0 - 2.0 * q[1] * q[1] - 2.0 * q[2] * q[2],
            2.0 * q[0] * q[1] - 2.0 * q[3] * q[2],
            2.0 * q[0] * q[2] + 2.0 * q[3] * q[1],
            0.0,
        ],
        [
            2.0 * q[0] * q[1] + 2.0 * q[3] * q[2],
            1.0 - 2.0 * q[0] * q[0] - 2.0 * q[2] * q[2],
            2.0 * q[1] * q[2] - 2.0 * q[3] * q[0],
            0.0,
        ],
        [
            2.0 * q[0] * q[2] - 2.0 * q[3] * q[1],
            2.0 * q[1] * q[2] + 2.0 * q[3] * q[0],
            1.0 - 2.0 * q[0] * q[0] - 2.0 * q[1] * q[1],
            0.0,
        ],
    ]
}

/// `R_StudioCalcBoneAdj` with `dadt` 0, both controller arrays the same and a closed mouth
/// (the one call of `SV_StudioSetupBones`). `adj` holds what the controllers do to the bones.
fn calc_bone_adj(model: &StudioPoseData, controller: [u8; 4]) -> [f32; 8] {
    let dadt = 0.0f32;
    let mut adj = [0.0f32; 8];
    for (j, bc) in model.controllers.iter().enumerate() {
        let i = bc.index;
        let value: f32;
        if i >= STUDIO_MOUTH {
            // The mouth is hardcoded at controller 4; `mouthopen` is 0 here.
            let mut v = (0.0f64 / 64.0) as f32;
            if f64::from(v) > 1.0 {
                v = 1.0;
            }
            value = ((1.0 - f64::from(v)) * f64::from(bc.start) + f64::from(v) * f64::from(bc.end))
                as f32;
        } else {
            let c = |k: usize| f32::from(controller.get(k).copied().unwrap_or(0));
            let i = i as usize;
            if bc.kind & STUDIO_RLOOP != 0 {
                // The source wraps the 360 degrees when its two controller arrays differ by
                // more than 128 (and then indexes them by `j`, not `i`); both are the same
                // array here, so that branch is dead and left out.
                value = ((f64::from(c(i) * dadt) + f64::from(c(i)) * (1.0 - f64::from(dadt)))
                    * (360.0 / 256.0)
                    + f64::from(bc.start)) as f32;
            } else {
                let mut v = ((f64::from(c(i) * dadt) + f64::from(c(i)) * (1.0 - f64::from(dadt)))
                    / 255.0) as f32;
                v = v.clamp(0.0, 1.0);
                value = ((1.0 - f64::from(v)) * f64::from(bc.start)
                    + f64::from(v) * f64::from(bc.end)) as f32;
            }
        }
        match bc.kind & STUDIO_TYPES {
            STUDIO_XR | STUDIO_YR | STUDIO_ZR => {
                adj[j] = (f64::from(value) * (std::f64::consts::PI / 180.0)) as f32;
            }
            STUDIO_X | STUDIO_Y | STUDIO_Z => adj[j] = value,
            _ => {}
        }
    }
    adj
}

/// The animation value `n` entries after `pos`.
fn value_at(model: &PoseGroup<'_>, pos: usize, n: i32) -> Option<f32> {
    let at = pos.checked_add(usize::try_from(n).ok()?.checked_mul(2)?)?;
    model.anim_value(at).map(|(_, _, v)| f32::from(v))
}

/// Finds the run of animation values that holds frame `frame` of the channel at `start`:
/// the position of its header and the frame's index in it (the `while` of the source).
/// `None` when the data ends first, or at a run of no frames (a real run has at least one):
/// every step then takes a frame off `frame` or is refused, so the walk is bounded by the
/// frame number and the sizes of the runs, not by the file.
fn find_run(model: &PoseGroup<'_>, start: usize, frame: i32) -> Option<(usize, i32, i32, i32)> {
    let mut pos = start;
    let mut k = frame;
    loop {
        let (valid, total, _) = model.anim_value(pos)?;
        if total == 0 {
            return None;
        }
        if i32::from(total) <= k {
            k -= i32::from(total);
            pos = pos.checked_add((usize::from(valid) + 1) * 2)?;
        } else {
            return Some((pos, k, i32::from(valid), i32::from(total)));
        }
    }
}

/// `R_StudioCalcBoneQuaterion`. `None` when the animation data runs out.
fn calc_bone_quaternion(
    model: &PoseGroup<'_>,
    frame: i32,
    s: f32,
    bone: &RawBone,
    anim: (usize, [u16; 6]),
    adj: &[f32; 8],
) -> Option<[f32; 4]> {
    let (base, offsets) = anim;
    let mut angle1 = [0.0f32; 3];
    let mut angle2 = [0.0f32; 3];
    for j in 0..3 {
        if offsets[j + 3] == 0 {
            angle1[j] = bone.value[j + 3];
            angle2[j] = bone.value[j + 3];
        } else {
            let (pos, k, valid, total) =
                find_run(model, base + usize::from(offsets[j + 3]), frame)?;
            let (a1, a2);
            // "Bah, missing blend!": the frames of a run are not blended here, the two angles
            // are the neighbours and `s` blends the quaternions below.
            if valid > k {
                a1 = value_at(model, pos, k + 1)?;
                if valid > k + 1 {
                    a2 = value_at(model, pos, k + 2)?;
                } else if total > k + 1 {
                    a2 = a1;
                } else {
                    a2 = value_at(model, pos, valid + 2)?;
                }
            } else {
                a1 = value_at(model, pos, valid)?;
                if total > k + 1 {
                    a2 = a1;
                } else {
                    a2 = value_at(model, pos, valid + 2)?;
                }
            }
            angle1[j] = bone.value[j + 3] + a1 * bone.scale[j + 3];
            angle2[j] = bone.value[j + 3] + a2 * bone.scale[j + 3];
        }
        let controller = bone.bonecontroller[j + 3];
        if controller != -1 {
            let a = adj[controller as usize];
            angle1[j] += a;
            angle2[j] += a;
        }
    }
    if angle1 != angle2 {
        Some(quaternion_slerp(
            angle_quaternion(angle1),
            angle_quaternion(angle2),
            s,
        ))
    } else {
        Some(angle_quaternion(angle1))
    }
}

/// `R_StudioCalcBonePosition` (the `REHLDS_FIXES` branches: `long double` is taken as `f64`).
fn calc_bone_position(
    model: &PoseGroup<'_>,
    frame: i32,
    s: f32,
    bone: &RawBone,
    anim: (usize, [u16; 6]),
    adj: &[f32; 8],
) -> Option<[f32; 3]> {
    let (base, offsets) = anim;
    let mut pos = [0.0f32; 3];
    for j in 0..3 {
        pos[j] = bone.value[j];
        if offsets[j] != 0 {
            let (at, k, valid, total) = find_run(model, base + usize::from(offsets[j]), frame)?;
            let scale = f64::from(bone.scale[j]);
            let blend = |v1: f32, v2: f32| {
                (f64::from(v1) * f64::from(1.0 - s) + f64::from(s) * f64::from(v2)) * scale
            };
            let delta = if valid > k {
                if valid > k + 1 {
                    blend(value_at(model, at, k + 1)?, value_at(model, at, k + 2)?)
                } else {
                    f64::from(value_at(model, at, k + 1)?) * scale
                }
            } else if total <= k + 1 {
                blend(value_at(model, at, valid)?, value_at(model, at, valid + 2)?)
            } else {
                f64::from(value_at(model, at, valid)?) * scale
            };
            pos[j] = (f64::from(pos[j]) + delta) as f32;
        }
        let controller = bone.bonecontroller[j];
        if controller != -1 {
            pos[j] += adj[controller as usize];
        }
    }
    Some(pos)
}

/// Every bone of the animation whose first `mstudioanim_t` is at `anim_base` of `group`, at
/// frame `whole` plus `s` (the loop of `R_StudioCalcBoneQuaterion` and
/// `R_StudioCalcBonePosition` over the bones).
fn calc_set(
    set: &mut BoneSet,
    model: &StudioPoseData,
    group: &PoseGroup<'_>,
    anim_base: usize,
    whole: i32,
    s: f32,
    adj: &[f32; 8],
) -> Option<()> {
    let num_bones = model.bones.len();
    set.q.clear();
    set.q.resize(num_bones, [0.0f32; 4]);
    set.pos.clear();
    set.pos.resize(num_bones, [0.0f32; 3]);
    for (bone, raw) in model.bones.iter().enumerate() {
        let anim = group.anim_entry(anim_base, bone)?;
        set.q[bone] = calc_bone_quaternion(group, whole, s, raw, anim, adj)?;
        set.pos[bone] = calc_bone_position(group, whole, s, raw, anim, adj)?;
    }
    Some(())
}

/// `SlerpBones` of the game's blending interface: `dst` becomes `dst` blended towards `src` by
/// `s` (clamped to 0..=1; a NaN is 0, as the original's `s >= 0` test makes it).
fn slerp_bones(dst: &mut BoneSet, src: &BoneSet, s: f32) {
    let s = if s >= 0.0 { s.min(1.0) } else { 0.0 };
    let s1 = 1.0 - s;
    for i in 0..dst.q.len() {
        dst.q[i] = quaternion_slerp(dst.q[i], src.q[i], s);
        for c in 0..3 {
            dst.pos[i][c] = dst.pos[i][c] * s1 + src.pos[i][c] * s;
        }
    }
}

/// Blends `sets[src]` into `sets[dst]` (`dst < src`).
fn blend_into(sets: &mut [BoneSet; 4], dst: usize, src: usize, s: f32) {
    let (low, high) = sets.split_at_mut(src);
    slerp_bones(&mut low[dst], &high[0], s);
}

/// One axis of a nine-blend sequence: which of the two cells of the 3-wide grid the weight
/// `v` (0..=255) lies in (the first at or below 127, the second above) and the weight inside
/// the cell (`2 * v / 255`, or `2 * (v - 127) / 255` above 127).
fn nine_blend_axis(v: f32) -> (usize, f32) {
    let v = f64::from(v);
    let (cell, twice) = if v > 127.0 {
        (1, v - 127.0 + v - 127.0)
    } else {
        (0, v + v)
    };
    (cell, (f64::from(twice as f32) / 255.0) as f32)
}

/// `Server_GetBlendingInterface`'s `SV_StudioSetupBones` of the retail `mp.dll` (build 10210,
/// the function at `0x10056910`, read 2026-11-28 in IDA), for the whole model (`iBone` -1) of
/// an entity that has an `edict` (every caller does):
///
/// - a sequence of nine blends (the player models') is a 3x3 grid, columns the yaw blend and
///   rows the pitch blend of the game's player (`m_flYaw`, `m_flPitch`; the `pblending` of
///   the engine is not read): the four animations around the weights are posed and blended
///   along the columns, then the rows. Any other sequence of more than one blend blends its
///   first two by `blending[0] / 255`;
/// - a nine-blend sequence below 101 that is neither 8 nor 9 takes its lower body from the
///   sequence `m_iGaitsequence` at frame 0 (blend 0): every bone from the model's start up to
///   `Bip01 Spine`, and from the first child of `Bip01 Pelvis` after it (the legs) on, until
///   the next `Bip01 Spine`;
/// - for an entity the yaw of `angles` is to be [`PlayerStudioState::yaw`]. A pose of the player
///   movement is made without an entity, and then it is the yaw of the entity's angles.
///
/// The retail function has no step that zeroes the root's X and Y.
#[allow(clippy::too_many_arguments)]
pub fn setup_bones_into(
    cache: &mut Bones,
    model: &StudioPoseData,
    frame: f32,
    sequence: i32,
    angles: Vec3,
    origin: Vec3,
    controller: [u8; 4],
    blending: [u8; 2],
    game: PlayerStudioState,
) -> Option<()> {
    let sequence = usize::try_from(sequence)
        .ok()
        .filter(|&s| s < model.sequences.len())
        .unwrap_or(0);
    let seq = model.sequences.get(sequence)?;
    if !frame.is_finite() {
        return None;
    }
    // The animations of the sequence's group: the model file, or its `IDSQ` file (`None` when
    // that was not supplied, which leaves the model to be traced as a box).
    let group = model.pose_group(seq.seqgroup)?;
    let num_bones = model.bones.len();
    // One blend's table of per-bone `mstudioanim_t` (12 bytes a bone).
    let stride = num_bones.checked_mul(12)?;

    let f = if seq.numframes > 1 {
        (seq.numframes - 1) as f32 * frame / 256.0
    } else {
        0.0
    };
    let adj = calc_bone_adj(model, controller);
    let whole = f as i32;
    if whole < 0 {
        return None;
    }
    let s = f - whole as f32;

    if seq.numblends == 9 {
        let (col, wx) = nine_blend_axis(game.blend_x);
        let (row, wy) = nine_blend_axis(game.blend_y);
        let first = col + 3 * row;
        for (set, blend) in [first, first + 1, first + 3, first + 4]
            .into_iter()
            .enumerate()
        {
            let at = seq.animindex.checked_add(stride.checked_mul(blend)?)?;
            calc_set(&mut cache.sets[set], model, &group, at, whole, s, &adj)?;
        }
        blend_into(&mut cache.sets, 0, 1, wx);
        blend_into(&mut cache.sets, 2, 3, wx);
        blend_into(&mut cache.sets, 0, 2, wy);
    } else {
        calc_set(
            &mut cache.sets[0],
            model,
            &group,
            seq.animindex,
            whole,
            s,
            &adj,
        )?;
        if seq.numblends > 1 {
            let second = seq.animindex.checked_add(stride)?;
            calc_set(&mut cache.sets[1], model, &group, second, whole, s, &adj)?;
            // `*pblending / 255.0f`.
            blend_into(&mut cache.sets, 0, 1, f32::from(blending[0]) / 255.0);
        }
    }

    if seq.numblends == 9 && sequence < 101 && sequence != 8 && sequence != 9 {
        let gait = usize::try_from(game.gait_sequence)
            .ok()
            .filter(|&g| g < model.sequences.len())
            .unwrap_or(0);
        let gait_seq = model.sequences.get(gait)?;
        let gait_group = model.pose_group(gait_seq.seqgroup)?;
        calc_set(
            &mut cache.sets[1],
            model,
            &gait_group,
            gait_seq.animindex,
            0,
            0.0,
            &adj,
        )?;
        let (body, legs) = cache.sets.split_at_mut(1);
        let (body, legs) = (&mut body[0], &legs[0]);
        let mut copy = true;
        for (i, bone) in model.bones.iter().enumerate() {
            if bone.is_named("Bip01 Spine") {
                copy = false;
                continue;
            }
            // A bone without a parent has no parent named so (the original reads the memory
            // before the bone table there).
            let under_pelvis = usize::try_from(bone.parent)
                .ok()
                .and_then(|p| model.bones.get(p))
                .is_some_and(|p| p.is_named("Bip01 Pelvis"));
            if under_pelvis {
                copy = true;
            }
            if copy {
                body.q[i] = legs.q[i];
                body.pos[i] = legs.pos[i];
            }
        }
    }

    let rotation = angle_matrix(angles, origin);
    cache.transforms.clear();
    cache.transforms.reserve(num_bones);
    for (bone, raw) in model.bones.iter().enumerate() {
        let mut m = quaternion_matrix(cache.sets[0].q[bone]);
        m[0][3] = cache.sets[0].pos[bone][0];
        m[1][3] = cache.sets[0].pos[bone][1];
        m[2][3] = cache.sets[0].pos[bone][2];
        let parent = usize::try_from(raw.parent).ok();
        let out = match parent {
            None => concat_transforms(&rotation, &m),
            // Parents come first (checked when the model was read).
            Some(p) => concat_transforms(cache.transforms.get(p)?, &m),
        };
        cache.transforms.push(out);
    }
    Some(())
}

/// `SV_SetStudioHullPlane`.
fn hull_plane(bone: &Mat34, k: usize, dist: f32) -> Plane {
    let normal = Vec3::new(bone[0][k], bone[1][k], bone[2][k]);
    Plane {
        normal,
        dist: normal.z * bone[2][3] + normal.y * bone[1][3] + normal.x * bone[0][3] + dist,
        plane_type: PLANE_NOT_AXIAL,
    }
}

/// The six planes of a hitbox in the pose of its bone, as `R_StudioHull` makes them.
pub fn hitbox_planes(bone: &Mat34, bbmin: Vec3, bbmax: Vec3) -> [Plane; 6] {
    [
        hull_plane(bone, 0, bbmax.x),
        hull_plane(bone, 0, bbmin.x),
        hull_plane(bone, 1, bbmax.y),
        hull_plane(bone, 1, bbmin.y),
        hull_plane(bone, 2, bbmax.z),
        hull_plane(bone, 2, bbmin.z),
    ]
}

/// The hull that the middle of a box of half the size `size` is traced through.
pub fn hitbox_hull(mut planes: [Plane; 6], size: Vec3) -> BoxHull {
    for (i, plane) in planes.iter_mut().enumerate() {
        let grow = (plane.normal.x * size.x).abs()
            + (plane.normal.y * size.y).abs()
            + (plane.normal.z * size.z).abs();
        if i % 2 == 0 {
            plane.dist += grow;
        } else {
            plane.dist -= grow;
        }
    }
    BoxHull::from_planes(planes)
}

/// A hitbox in the pose of its model.
#[derive(Debug, Clone, Copy)]
pub struct Hitbox {
    pub planes: [Plane; 6],
    pub group: i32,
}

/// How an entity shows its model.
#[derive(Debug, Clone, Copy)]
pub struct Shown {
    pub origin: Vec3,
    pub angles: Vec3,
    pub frame: f32,
    pub sequence: i32,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
}

/// The hitboxes that a move meets instead of the box of the entity (`PM_HullForStudioModel`),
/// or `None` for a model without the flag or one that cannot be posed.
pub fn hitboxes_for_moves(model: &StudioPoseData, shown: &Shown) -> Option<Arc<[Hitbox]>> {
    let Shown { origin, angles, .. } = *shown;
    if model.flags & STUDIO_TRACE_HITBOX == 0
        || model.hitboxes.is_empty()
        || !in_world(origin)
        || !angles.is_finite()
    {
        return None;
    }
    let mut bones = Bones::default();
    setup_bones_into(
        &mut bones,
        model,
        shown.frame,
        shown.sequence,
        Vec3::new(-angles.x, angles.y, angles.z),
        origin,
        shown.controller,
        shown.blending,
        PlayerStudioState::NON_PLAYER,
    )?;
    let hitboxes = model.hitboxes.iter().map(|hitbox| {
        let bone = bones.transforms.get(hitbox.bone)?;
        Some(Hitbox {
            planes: hitbox_planes(bone, hitbox.bbmin, hitbox.bbmax),
            group: hitbox.group,
        })
    });
    hitboxes.collect()
}

/// The model in the bytes of a file, when moves meet its hitboxes.
pub fn model_with_hitboxes(bytes: &[u8]) -> Option<Arc<StudioPoseData>> {
    // `studiohdr_t::flags`.
    let flags = bytes.get(136..140)?.try_into().ok()?;
    if i32::from_le_bytes(flags) & STUDIO_TRACE_HITBOX == 0 {
        return None;
    }
    StudioPoseData::parse(bytes).ok().map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slerp_of_equal_quaternions_is_that_quaternion() {
        let q = angle_quaternion([0.1, 0.2, 0.3]);
        let r = quaternion_slerp(q, q, 0.5);
        for i in 0..4 {
            assert!((r[i] - q[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn angle_matrix_of_yaw_90_turns_x_into_y() {
        let m = angle_matrix(Vec3::new(0.0, 90.0, 0.0), Vec3::new(1.0, 2.0, 3.0));
        assert!((m[0][0]).abs() < 1e-6 && (m[1][0] - 1.0).abs() < 1e-6);
        assert_eq!((m[0][3], m[1][3], m[2][3]), (1.0, 2.0, 3.0));
    }
}
