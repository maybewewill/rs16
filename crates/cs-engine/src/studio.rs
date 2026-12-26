//! Studio model hitboxes for traces: the pose of a model and the hull of each of its hitboxes,
//! as the original server clips a bullet against a player.
//!
//! Ported from ReHLDS `rehlds/engine/r_studio.cpp` (`SV_StudioSetupBones`, `R_StudioHull`,
//! `SV_SetStudioHullPlane`, `R_StudioCalcBoneAdj`, `R_StudioCalcBoneQuaterion`,
//! `R_StudioCalcBonePosition`, `R_StudioSlerpBones`, `R_StudioPlayerBlend`,
//! `SV_StudioPlayerTracePose`, `SV_HullForStudioModel`, `R_CheckStudioCache`,
//! `R_AddToStudioCache`) and `rehlds/engine/mathlib.cpp` (`AngleMatrix`, `R_ConcatTransforms`,
//! `VectorCompare`), read 2026-11-22. The multi-hull clip itself is
//! `SV_SingleClipMoveToEntity` in `trace_ents.rs`, and the pose code is in `cs_pm::studio`, where
//! the movement needs it, too.
//!
//! Choices, all of them named where they are made:
//! - the `REHLDS_FIXES` branches are taken, as in `physics.rs` (the `long double` arithmetic of
//!   `R_StudioCalcBonePosition`, shield hitbox 20);
//! - animations of another sequence group (`seqgroup != 0`) come from that group's `IDSQ` file
//!   (`R_GetAnim` loads `mstudioseqgroup_t::name`); they are attached when the model is
//!   precached (`Precache::load_studio`), and a model whose group file is missing is traced
//!   as a box;
//! - the cache (32 poses, inline `[StudioHull; 24]` per entry) persists on `WorldLinks` across
//!   traces and frames, keyed on full pose state (including `origin`, `angles`, `frame`,
//!   `sequence`, `controller`, `blending`, `size`, `model`, `model_ptr`, `skip_shield`) so
//!   `sv_unlag` rewind invalidates automatically and the result never depends on cache state.

use std::cell::{Ref, RefCell};
use std::ops::Deref;
use std::sync::Arc;

use cs_assets::bsp::Plane;
use cs_assets::mdl::{RawSequence, STUDIO_TRACE_HITBOX, StudioPoseData};
use cs_pm::studio::{
    Bones, Mat34, PLANE_NOT_AXIAL, STUDIO_XR, STUDIO_YR, STUDIO_ZR, hitbox_hull, hitbox_planes,
    setup_bones_into,
};
use glam::Vec3;

use crate::collision::BoxHull;
use crate::edict::{EdictId, EntVars, PlayerStudioState};
use crate::game::EngineApi;
use crate::world::consts::{FL_CLIENT, FL_MONSTER};

/// Fixed-ring studio hitbox pose cache capacity (covers a full 32-player server within a frame).
const STUDIO_CACHE_SIZE: usize = 32;
/// Inline hitbox hull capacity per cached pose (all CS 1.6 models have `<= 21` hitboxes).
const MAX_INLINE_STUDIO_HULLS: usize = 24;
/// `SV_StudioShieldHitbox` with `REHLDS_FIXES` (21 without; the same hulls result for the
/// models of CS, which have 21 hitboxes at most).
const SHIELD_HITBOX: usize = 20;
/// One hitbox as a clipping hull (`studio_hull[i]`) with its hitgroup
/// (`studio_hull_hitgroup[i]`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct StudioHull {
    pub(crate) hull: BoxHull,
    pub(crate) group: i32,
}

impl StudioHull {
    #[inline]
    fn empty() -> Self {
        Self {
            hull: BoxHull::from_planes(
                [Plane {
                    normal: Vec3::Z,
                    dist: 0.0,
                    plane_type: PLANE_NOT_AXIAL,
                }; 6],
            ),
            group: 0,
        }
    }
}

/// Inline hitbox hull array for a posed studio model (`0` heap allocations for every model with
/// `<= 24` hitboxes, including all CS 1.6 players and hostages; falls back to `Arc<[StudioHull]>`
/// for custom models with more than 24 hitboxes).
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum StudioHullSet {
    Inline {
        hulls: [StudioHull; MAX_INLINE_STUDIO_HULLS],
        len: u8,
    },
    Overflow(Arc<[StudioHull]>),
}

impl Deref for StudioHullSet {
    type Target = [StudioHull];

    #[inline]
    fn deref(&self) -> &[StudioHull] {
        match self {
            Self::Inline { hulls, len } => &hulls[..usize::from(*len)],
            Self::Overflow(arc) => arc,
        }
    }
}

#[derive(Clone)]
struct CacheEntry {
    model: u16,
    model_ptr: usize,
    frame: f32,
    sequence: i32,
    angles: Vec3,
    origin: Vec3,
    size: Vec3,
    controller: [u8; 4],
    blending: [u8; 2],
    /// Not in the key of the original's cache, which then serves a pose with the shield for
    /// one without (and the other way round) until it is flushed; here it is in the key.
    skip_shield: bool,
    /// The game's player state the pose was made with (see [`PlayerStudioState`]).
    pose: PlayerStudioState,
    /// `None`: the pose could not be made (also remembered, so a model that cannot be posed
    /// costs one attempt per pose).
    hulls: Option<StudioHullSet>,
}

impl CacheEntry {
    fn empty() -> Self {
        Self {
            model: 0,
            model_ptr: 0,
            frame: 0.0,
            sequence: 0,
            angles: Vec3::ZERO,
            origin: Vec3::ZERO,
            size: Vec3::ZERO,
            controller: [0; 4],
            blending: [0; 2],
            skip_shield: false,
            pose: PlayerStudioState::NON_PLAYER,
            hulls: None,
        }
    }
}

/// Persistent 32-entry fixed-ring `rgStudioCache` stored on [`crate::world::WorldLinks`].
/// Backed by a single heap slab allocated once (`capacity == 32`) so `WorldLinks` / `Server` stay
/// small on the stack while every pose with `<= 24` hitboxes requires zero per-miss allocations
/// and cache hits borrow `&[StudioHull]` directly with zero copies.
#[derive(Default)]
pub(crate) struct StudioCache {
    entries: Vec<CacheEntry>,
    /// Slot the next entry overwrites once `entries.len() == STUDIO_CACHE_SIZE`.
    next: usize,
    /// Bone setups done (the cache misses): the work the traces cost.
    setups: usize,
    /// Reusable bone-evaluation scratch buffers to avoid per-miss heap allocations.
    bones: Bones,
}

impl StudioCache {
    /// `R_CheckStudioCache`: the keys are compared exactly (`VectorCompare`, `memcmp`).
    #[allow(clippy::too_many_arguments)]
    fn find_index(
        &self,
        model: u16,
        model_ptr: usize,
        frame: f32,
        sequence: i32,
        angles: Vec3,
        origin: Vec3,
        size: Vec3,
        controller: [u8; 4],
        blending: [u8; 2],
        skip_shield: bool,
        pose: PlayerStudioState,
    ) -> Option<usize> {
        self.entries.iter().position(|c| {
            c.skip_shield == skip_shield
                && c.pose == pose
                && c.model == model
                && c.model_ptr == model_ptr
                && c.frame == frame
                && c.sequence == sequence
                && c.angles == angles
                && c.origin == origin
                && c.size == size
                && c.controller == controller
                && c.blending == blending
        })
    }

    /// Allocates or claims the next fixed-ring slot (`0..STUDIO_CACHE_SIZE`) without ever growing
    /// past `STUDIO_CACHE_SIZE`.
    fn alloc_slot(&mut self) -> usize {
        if self.entries.len() < STUDIO_CACHE_SIZE {
            if self.entries.capacity() == 0 {
                self.entries.reserve_exact(STUDIO_CACHE_SIZE);
            }
            let idx = self.entries.len();
            self.entries.push(CacheEntry::empty());
            idx
        } else {
            let idx = self.next;
            self.next = (self.next + 1) % STUDIO_CACHE_SIZE;
            idx
        }
    }

    /// Evaluates bone transforms and populates the next ring slot in place (`R_StudioHull` +
    /// `R_AddToStudioCache`), returning the slot index.
    #[allow(clippy::too_many_arguments)]
    fn build_and_insert(
        &mut self,
        cache_model: u16,
        model_ptr: usize,
        model: &StudioPoseData,
        frame: f32,
        sequence: i32,
        angles: Vec3,
        origin: Vec3,
        size: Vec3,
        controller: [u8; 4],
        blending: [u8; 2],
        skip_shield: bool,
        pose: PlayerStudioState,
    ) -> usize {
        let angles2 = Vec3::new(-angles.x, angles.y, angles.z);
        let posed = setup_bones_into(
            &mut self.bones,
            model,
            frame,
            sequence,
            Vec3::new(angles2.x, pose.yaw(), angles2.z),
            origin,
            controller,
            blending,
            pose,
        )
        .is_some();
        self.setups += 1;

        let slot = self.alloc_slot();
        let entry = &mut self.entries[slot];
        entry.model = cache_model;
        entry.model_ptr = model_ptr;
        entry.frame = frame;
        entry.sequence = sequence;
        entry.angles = angles;
        entry.origin = origin;
        entry.size = size;
        entry.controller = controller;
        entry.blending = blending;
        entry.skip_shield = skip_shield;
        entry.pose = pose;

        if !posed {
            entry.hulls = None;
            return slot;
        }

        let expected =
            model.hitboxes.len() - usize::from(skip_shield && model.hitboxes.len() > SHIELD_HITBOX);
        let transforms = &self.bones.transforms;
        if expected <= MAX_INLINE_STUDIO_HULLS {
            if !matches!(entry.hulls, Some(StudioHullSet::Inline { .. })) {
                entry.hulls = Some(StudioHullSet::Inline {
                    hulls: [StudioHull::empty(); MAX_INLINE_STUDIO_HULLS],
                    len: 0,
                });
            }
            let ok = if let Some(StudioHullSet::Inline { hulls, len }) = &mut entry.hulls {
                let mut count = 0usize;
                let mut valid = true;
                for (i, hitbox) in model.hitboxes.iter().enumerate() {
                    if skip_shield && i == SHIELD_HITBOX {
                        continue;
                    }
                    let Some(bone) = transforms.get(hitbox.bone) else {
                        valid = false;
                        break;
                    };
                    hulls[count] =
                        make_studio_hull(bone, hitbox.bbmin, hitbox.bbmax, size, hitbox.group);
                    count += 1;
                }
                *len = count as u8;
                valid
            } else {
                false
            };
            if !ok {
                entry.hulls = None;
            }
        } else {
            let mut hulls = Vec::with_capacity(expected);
            let mut valid = true;
            for (i, hitbox) in model.hitboxes.iter().enumerate() {
                if skip_shield && i == SHIELD_HITBOX {
                    continue;
                }
                let Some(bone) = transforms.get(hitbox.bone) else {
                    valid = false;
                    break;
                };
                hulls.push(make_studio_hull(
                    bone,
                    hitbox.bbmin,
                    hitbox.bbmax,
                    size,
                    hitbox.group,
                ));
            }
            entry.hulls = valid.then(|| StudioHullSet::Overflow(hulls.into()));
        }
        slot
    }
}

/// `SV_StudioSetupBones` for the whole model (`iBone` -1): the transform of every bone.
/// `None` for a model without sequences, one whose sequence keeps its animations in another
/// file, or a frame or animation data that is out of range (the original would read memory
/// there). A sequence out of range is sequence 0, as in the source. `game` is what the game's
/// player holds for the pose (see [`setup_bones_into`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn setup_bones(
    model: &StudioPoseData,
    frame: f32,
    sequence: i32,
    angles: Vec3,
    origin: Vec3,
    controller: [u8; 4],
    blending: [u8; 2],
    game: PlayerStudioState,
) -> Option<Vec<Mat34>> {
    let mut tmp = Bones::default();
    let angles = Vec3::new(angles.x, game.yaw(), angles.z);
    setup_bones_into(
        &mut tmp, model, frame, sequence, angles, origin, controller, blending, game,
    )?;
    Some(tmp.transforms)
}

/// Builds a single world-space hitbox `StudioHull` grown by `size` from its bone transform.
fn make_studio_hull(bone: &Mat34, bbmin: Vec3, bbmax: Vec3, size: Vec3, group: i32) -> StudioHull {
    StudioHull {
        hull: hitbox_hull(hitbox_planes(bone, bbmin, bbmax), size),
        group,
    }
}

/// `R_StudioPlayerBlend`: the blend weight (0..=255 for a pitch inside the sequence's range)
/// a pitch maps to, and the pitch left over for the bones.
fn player_blend(seq: &RawSequence, pitch: &mut f32) -> i32 {
    let start = seq.blendstart[0];
    let end = seq.blendend[0];
    let mut blend = (f64::from(*pitch) * 3.0) as i32;
    if (blend as f32) < start {
        blend = 0;
        *pitch -= (f64::from(start) / 3.0) as f32;
    } else if (blend as f32) <= end {
        let diff = end - start;
        if f64::from(diff) >= 0.1 {
            blend = ((blend as f32 - start) as f64 * 255.0 / f64::from(diff)) as i32;
            *pitch = 0.0;
        } else {
            blend = 127;
            *pitch = 0.0;
        }
    } else {
        blend = 255;
        *pitch = (f64::from(*pitch) - f64::from(end) / 3.0) as f32;
    }
    blend
}

/// `SV_StudioPlayerTracePose`: the angles, controllers and blending a player is traced in: the
/// pitch goes into the blend, the controllers stay centred. A sequence outside the model is
/// taken as 0, where the original reads past the table.
fn player_trace_pose(model: &StudioPoseData, v: &EntVars) -> (Vec3, [u8; 4], [u8; 2]) {
    let seq = model
        .sequences
        .get(usize::from(v.sequence))
        .or_else(|| model.sequences.first());
    let mut angles = v.angles;
    let blend = seq.map_or(0, |seq| player_blend(seq, &mut angles.x));
    (angles, [0x7F; 4], [blend as u8, 0])
}

/// What the retail game's blending interface reads from the entity: the player's state for a
/// client, what it answers for anything else.
///
/// Deviation: the retail game turns only players, so a bullet meets everything else as if its yaw
/// were 0. A thing that players meet by its hitboxes (`STUDIO_TRACE_HITBOX`) and that is no
/// monster is turned here, or bullets would fly through the corners of a turned crate.
fn game_pose(v: &EntVars, model: &StudioPoseData) -> PlayerStudioState {
    if v.flags & FL_CLIENT != 0 {
        return v.studio_state;
    }
    let mut pose = PlayerStudioState::NON_PLAYER;
    if model.flags & STUDIO_TRACE_HITBOX != 0 && v.flags & FL_MONSTER == 0 {
        pose.gait_yaw = v.angles.y;
    }
    pose
}

impl EngineApi<'_> {
    /// `SV_HullForStudioModel`: the hitbox hulls an entity with studio model `model` is clipped
    /// against by a move of the box `mins..maxs`, or `None` when it is clipped as its box (a
    /// box move of a model without the `STUDIO_TRACE_HITBOX` flag, a client when
    /// `sv_clienttrace` is 0, a model that has no hitboxes or cannot be posed). `origin` is
    /// where the entity is taken to be.
    ///
    /// `FTRACE_SIMPLEBOX` is not supported: the engine has no `trace_flags` (vanilla never sets
    /// them).
    pub(crate) fn studio_hulls(
        &self,
        v: &EntVars,
        model: &StudioPoseData,
        origin: Vec3,
        mins: Vec3,
        maxs: Vec3,
    ) -> Option<Ref<'_, [StudioHull]>> {
        let is_client = v.flags & FL_CLIENT != 0;
        let mut size = maxs - mins;
        let mut use_complex = false;
        let mut factor = 0.5f32;
        if size == Vec3::ZERO {
            use_complex = true;
            if is_client {
                // The cvar's default is 1 (`sv_clienttrace` of `sv_main.cpp`); a value that is
                // not a finite number counts as 0, as `cvar_f32` does.
                let clienttrace = self.cvars.get("sv_clienttrace").map_or(1.0, |c| c.as_f32());
                let clienttrace = if clienttrace.is_finite() {
                    clienttrace
                } else {
                    0.0
                };
                if clienttrace == 0.0 {
                    use_complex = false;
                } else {
                    size = Vec3::ONE;
                    factor = clienttrace * 0.5;
                }
            }
        }
        if model.flags & STUDIO_TRACE_HITBOX == 0 && !use_complex {
            return None;
        }
        if model.hitboxes.is_empty() {
            // Assumption: the original clips a model without hitboxes as a trace that never
            // leaves solid (an empty hull list); this clips it as a box instead.
            return None;
        }
        size *= factor;
        let skip_shield = v.gamestate == 1;
        let (angles, controller, blending) = if is_client {
            player_trace_pose(model, v)
        } else {
            (v.angles, v.controller, v.blending)
        };
        let pose = game_pose(v, model);
        let sequence = i32::from(v.sequence);

        let cache_model = v.modelindex;
        let model_ptr = std::ptr::from_ref(model) as usize;
        let hit_idx = self.world.studio_cache.borrow().find_index(
            cache_model,
            model_ptr,
            v.frame,
            sequence,
            angles,
            origin,
            size,
            controller,
            blending,
            skip_shield,
            pose,
        );
        let idx = match hit_idx {
            Some(idx) => idx,
            None => self.world.studio_cache.borrow_mut().build_and_insert(
                cache_model,
                model_ptr,
                model,
                v.frame,
                sequence,
                angles,
                origin,
                size,
                controller,
                blending,
                skip_shield,
                pose,
            ),
        };
        let cache = self.world.studio_cache.borrow();
        cache.entries[idx].hulls.as_ref()?;
        Some(Ref::map(cache, |c| {
            c.entries[idx]
                .hulls
                .as_deref()
                .expect("checked hulls.is_some()")
        }))
    }

    /// `GET_MODEL_PTR`: the studio model with model index `index` (the `modelindex` of an
    /// entity), `None` for model 0, a brush model, a file the loader did not find or one it could
    /// not parse. The game reads the sequences of a player model from it (`LookupSequence`,
    /// `LookupActivity`, `GetSequenceInfo`).
    pub fn studio_model(&self, index: u16) -> Option<Arc<StudioPoseData>> {
        self.precache.studio_model(index).cloned()
    }

    /// `SetController` (HLSDK `animation.cpp` 326-375, read 2026-11-23) behind
    /// `CBaseAnimating::SetBoneController`: sets `pev->controller[controller]` from `value` and
    /// the model's range for that controller. Returns the value the controller now stands for;
    /// `value` itself when the model has no such controller, `None` when there is no model.
    /// Quirk kept: controller 4 (the mouth) writes past `controller[4]`, into `blending[0]`.
    pub fn set_bone_controller(
        &mut self,
        id: EdictId,
        controller: usize,
        mut value: f32,
    ) -> Option<f32> {
        let model = self.studio_model(self.ent(id)?.modelindex)?;
        let mut all = model.controllers.iter();
        let Some(bc) = all.find(|c| c.index == controller as i32) else {
            return Some(value);
        };
        if bc.kind & (STUDIO_XR | STUDIO_YR | STUDIO_ZR) != 0 {
            if bc.end < bc.start {
                value = -value;
            }
            if bc.end > bc.start + 359.0 {
                if value > 360.0 {
                    value -= (f64::from(value) / 360.0) as i64 as f32 * 360.0;
                } else if value < 0.0 {
                    value += ((f64::from(value) / -360.0) + 1.0) as i64 as f32 * 360.0;
                }
            } else {
                if value > (bc.start + bc.end) / 2.0 + 180.0 {
                    value -= 360.0;
                }
                if value < (bc.start + bc.end) / 2.0 - 180.0 {
                    value += 360.0;
                }
            }
        }
        let span = bc.end - bc.start;
        let setting = ((255.0 * (value - bc.start) / span) as i64).clamp(0, 255) as u8;
        let v = self.ent_mut(id)?;
        match controller {
            0..=3 => v.controller[controller] = setting,
            4 => v.blending[0] = setting,
            _ => {}
        }
        Some(f32::from(setting) * (1.0 / 255.0) * span + bc.start)
    }

    /// World-space oriented bounding boxes `(hitgroup, [8 corners])` for every hitbox of `id`'s
    /// posed studio model (`sv_showhitboxes`). Returns `None` if `id` is invalid or has no posed
    /// studio model with hitboxes.
    pub fn studio_hitbox_boxes(&self, id: EdictId) -> Option<Vec<(i32, [Vec3; 8])>> {
        let v = self.ent(id)?;
        let model = self.precache.studio_model(v.modelindex)?;
        if model.hitboxes.is_empty() {
            return None;
        }
        let is_client = v.flags & FL_CLIENT != 0;
        let skip_shield = v.gamestate == 1;
        let (angles, controller, blending) = if is_client {
            player_trace_pose(model, v)
        } else {
            (v.angles, v.controller, v.blending)
        };
        let angles2 = Vec3::new(-angles.x, angles.y, angles.z);
        let bones = setup_bones(
            model,
            v.frame,
            i32::from(v.sequence),
            angles2,
            v.origin,
            controller,
            blending,
            game_pose(v, model),
        )?;
        let xform = |b: &Mat34, p: [f32; 3]| -> Vec3 {
            Vec3::new(
                b[0][0] * p[0] + b[0][1] * p[1] + b[0][2] * p[2] + b[0][3],
                b[1][0] * p[0] + b[1][1] * p[1] + b[1][2] * p[2] + b[1][3],
                b[2][0] * p[0] + b[2][1] * p[1] + b[2][2] * p[2] + b[2][3],
            )
        };
        let mut out = Vec::with_capacity(model.hitboxes.len());
        for (i, hb) in model.hitboxes.iter().enumerate() {
            if skip_shield && i == SHIELD_HITBOX {
                continue;
            }
            let Some(bone) = bones.get(hb.bone) else {
                continue;
            };
            let lo = hb.bbmin;
            let hi = hb.bbmax;
            let corners = [
                xform(bone, [lo[0], lo[1], lo[2]]),
                xform(bone, [hi[0], lo[1], lo[2]]),
                xform(bone, [hi[0], hi[1], lo[2]]),
                xform(bone, [lo[0], hi[1], lo[2]]),
                xform(bone, [lo[0], lo[1], hi[2]]),
                xform(bone, [hi[0], lo[1], hi[2]]),
                xform(bone, [hi[0], hi[1], hi[2]]),
                xform(bone, [lo[0], hi[1], hi[2]]),
            ];
            out.push((hb.group, corners));
        }
        Some(out)
    }

    /// Bone setups the traces of this call made so far (cache misses). For tests that count
    /// work instead of time. Test-only (`test-hooks` feature).
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn studio_setups(&self) -> usize {
        self.world.studio_cache.borrow().setups
    }
}

/// What [`crate::world::WorldLinks`] holds for the persistent studio pose cache.
pub(crate) type SharedStudioCache = RefCell<StudioCache>;

#[cfg(test)]
mod tests {
    use super::*;

    const _: () = {
        const fn assert_send<T: Send>() {}
        assert_send::<StudioCache>();
        assert_send::<SharedStudioCache>();
    };

    #[test]
    fn studio_cache_holds_32_inline_entries_and_invalidates_on_origin_change() {
        let mut cache = StudioCache::default();
        assert!(std::mem::size_of::<StudioCache>() <= 256);

        for i in 0..STUDIO_CACHE_SIZE {
            let slot = cache.alloc_slot();
            cache.entries[slot] = CacheEntry {
                model: 2,
                model_ptr: 0x1000,
                frame: 0.0,
                sequence: i as i32,
                angles: Vec3::ZERO,
                origin: Vec3::new(i as f32 * 10.0, 0.0, 0.0),
                size: Vec3::splat(0.5),
                controller: [0x7F; 4],
                blending: [0, 0],
                skip_shield: true,
                pose: PlayerStudioState::NON_PLAYER,
                hulls: Some(StudioHullSet::Inline {
                    hulls: [StudioHull::empty(); MAX_INLINE_STUDIO_HULLS],
                    len: 20,
                }),
            };
        }
        assert_eq!(cache.entries.len(), STUDIO_CACHE_SIZE);
        assert_eq!(cache.entries.capacity(), STUDIO_CACHE_SIZE);
        for i in 0..STUDIO_CACHE_SIZE {
            let idx = cache
                .find_index(
                    2,
                    0x1000,
                    0.0,
                    i as i32,
                    Vec3::ZERO,
                    Vec3::new(i as f32 * 10.0, 0.0, 0.0),
                    Vec3::splat(0.5),
                    [0x7F; 4],
                    [0, 0],
                    true,
                    PlayerStudioState::NON_PLAYER,
                )
                .expect("cache hit");
            assert!(matches!(
                cache.entries[idx].hulls,
                Some(StudioHullSet::Inline { len: 20, .. })
            ));
        }
        // Origin change (e.g. `sv_unlag` rewind) misses immediately.
        assert!(
            cache
                .find_index(
                    2,
                    0x1000,
                    0.0,
                    0,
                    Vec3::ZERO,
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::splat(0.5),
                    [0x7F; 4],
                    [0, 0],
                    true,
                    PlayerStudioState::NON_PLAYER,
                )
                .is_none()
        );
        // 33rd entry overwrites ring slot 0 without reallocating.
        let cap = cache.entries.capacity();
        assert_eq!(cache.alloc_slot(), 0);
        assert_eq!(cache.entries.len(), STUDIO_CACHE_SIZE);
        assert_eq!(cache.entries.capacity(), cap);
    }

    #[test]
    fn player_blend_follows_the_pitch_range() {
        let seq = RawSequence {
            label: String::new(),
            fps: 30.0,
            flags: 0,
            activity: 0,
            actweight: 0,
            linearmovement: [0.0; 3],
            numframes: 1,
            numblends: 2,
            blendstart: [-45.0, 0.0],
            blendend: [45.0, 0.0],
            seqgroup: 0,
            animindex: 0,
        };
        let mut pitch = 0.0;
        assert_eq!(player_blend(&seq, &mut pitch), 127);
        assert_eq!(pitch, 0.0);
        let mut pitch = -30.0;
        assert_eq!(player_blend(&seq, &mut pitch), 0);
        assert_eq!(pitch, -30.0 + 15.0);
        let mut pitch = 30.0;
        assert_eq!(player_blend(&seq, &mut pitch), 255);
        assert_eq!(pitch, 30.0 - 15.0);
    }
}
