//! GoldSrc StudioModel v10 (`IDST`) parser, RLE animation decoder, skeletal skinning, and hitboxes.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use cs_vfs::Vfs;
use glam::{Mat4, Quat, Vec3};
use thiserror::Error;

use crate::bounds::{self, DecodeBudget};
use crate::wad::read_cstr;

pub const MDL_MAGIC: &[u8; 4] = b"IDST";
pub const IDSQ_MAGIC: &[u8; 4] = b"IDSQ";
pub const MDL_VERSION: i32 = 10;

/// Most bones / sequences [`StudioModel::parse`] accepts. The engine's own arrays hold 128 and
/// 2048 ([`MAXSTUDIOBONES`], the `StudioPoseData` limit); these leave room above them.
const MAX_PARSED_BONES: usize = 512;
const MAX_PARSED_SEQUENCES: usize = 4096;
/// Bone-frames [`studio_bounds`] evaluates at most (retail models stay below 210 000).
const MAX_BOUNDS_WORK: usize = 8 * 1024 * 1024;

pub const STUDIO_NF_FLATSHADE: i32 = 0x0001;
pub const STUDIO_NF_CHROME: i32 = 0x0002;
pub const STUDIO_NF_FULLBRIGHT: i32 = 0x0004;
pub const STUDIO_NF_ADDITIVE: i32 = 0x0020;
pub const STUDIO_NF_MASKED: i32 = 0x0040;
pub const STUDIO_NF_TWOSIDE: i32 = 0x0100;

pub const STUDIO_X: i32 = 0x0001;
pub const STUDIO_Y: i32 = 0x0002;
pub const STUDIO_Z: i32 = 0x0004;
pub const STUDIO_XR: i32 = 0x0008;
pub const STUDIO_YR: i32 = 0x0010;
pub const STUDIO_ZR: i32 = 0x0020;
pub const STUDIO_LX: i32 = 0x0040;
pub const STUDIO_LY: i32 = 0x0080;
pub const STUDIO_LZ: i32 = 0x0100;
pub const STUDIO_RLOOP: i32 = 0x8000;
/// `STUDIO_TYPES`: mask of the controller type bits (excludes `STUDIO_RLOOP`).
pub const STUDIO_TYPES: i32 = 0x7FFF;

/// Extra `mstudioseqdesc_t` motion & bounding-box metadata (offsets `+68..+120`) parsed from
/// GoldSrc StudioModel v10 headers without altering [`MdlSequence`]'s public struct layout.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SeqMotionMeta {
    pub motiontype: i32,
    pub motionbone: i32,
    pub linearmovement: Vec3,
    pub bbmin: Vec3,
    pub bbmax: Vec3,
}

static SEQ_MOTION_CACHE: OnceLock<Mutex<HashMap<u64, Vec<SeqMotionMeta>>>> = OnceLock::new();

fn mdl_motion_fingerprint(
    name: &str,
    num_bones: usize,
    num_seq: usize,
    first_anim_index: usize,
    last_anim_index: usize,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for &b in name.as_bytes() {
        mix(&mut h, u64::from(b));
    }
    mix(&mut h, num_bones as u64);
    mix(&mut h, num_seq as u64);
    mix(&mut h, first_anim_index as u64);
    mix(&mut h, last_anim_index as u64);
    h
}

#[derive(Debug, Error)]
pub enum MdlError {
    #[error("invalid StudioModel header or version (expected IDST v10)")]
    InvalidHeader,
    #[error("truncated MDL data: {0}")]
    Truncated(&'static str),
    #[error("MDL exceeds a decoder limit: {0}")]
    TooLarge(&'static str),
    #[error("VFS error: {0}")]
    Vfs(#[from] cs_vfs::VfsError),
}

#[derive(Debug, Clone)]
pub struct MdlBone {
    pub name: String,
    pub parent: i32,
    pub bonecontroller: [i32; 6],
    pub default_pos: Vec3,
    pub default_rot: Vec3,
    pub pos_scale: Vec3,
    pub rot_scale: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub struct MdlBoneController {
    pub bone: i32,
    pub kind: i32,
    pub start: f32,
    pub end: f32,
    pub rest: i32,
    pub index: i32,
}

#[derive(Debug, Clone)]
pub struct MdlAttachment {
    pub name: String,
    pub att_type: i32,
    pub bone: usize,
    pub org: Vec3,
}

#[derive(Debug, Clone)]
pub struct MdlSeqEvent {
    pub frame: i32,
    pub event: i32,
    pub ev_type: i32,
    pub options: String,
}

#[derive(Debug, Clone)]
pub struct MdlSeqGroup {
    pub label: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy)]
pub struct MdlHitbox {
    pub bone: usize,
    /// GoldSrc hitgroup: 0=generic, 1=head, 2=chest, 3=stomach, 4=left_arm, 5=right_arm, 6=left_leg, 7=right_leg.
    pub group: i32,
    pub bbmin: Vec3,
    pub bbmax: Vec3,
}

#[derive(Debug, Clone)]
pub struct MdlBoneAnim {
    /// Per-frame `[dx, dy, dz, rx, ry, rz]` decoded from RLE `mstudioanimvalue_t` (len == sequence.num_frames).
    pub frames: Vec<[f32; 6]>,
}

#[derive(Debug, Clone)]
pub struct MdlSequence {
    pub label: String,
    pub fps: f32,
    pub flags: i32,
    pub num_frames: usize,
    pub num_blends: usize,
    pub blend_type: [i32; 2],
    pub blend_start: [f32; 2],
    pub blend_end: [f32; 2],
    pub seqgroup: i32,
    pub anim_index: usize,
    pub events: Vec<MdlSeqEvent>,
    /// Per-bone animation channels for blend 0 (empty if sequence lives in an external seqgroup before load).
    pub bone_anims: Vec<MdlBoneAnim>,
    /// All blends `[blend_idx][bone_idx]` decoded for multi-blend evaluation.
    pub blends: Vec<Vec<MdlBoneAnim>>,
}

#[derive(Debug, Clone)]
pub struct MdlTexture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub flags: i32,
    pub rgba: Vec<u8>,
}

/// Unskinned mesh triangle vertex referencing bone indices.
#[derive(Debug, Clone, Copy)]
pub struct MdlVertexRef {
    pub pos: Vec3,
    pub normal: Vec3,
    pub bone: u8,
    pub norm_bone: u8,
    pub uv: [f32; 2],
    /// The normal the vertex is first drawn with in its submodel, in file order. A glow shell
    /// takes it for every corner the vertex has a part in.
    pub first_normal: Vec3,
    pub first_norm_bone: u8,
}

#[derive(Debug, Clone)]
pub struct MdlMesh {
    pub texture_index: usize,
    pub skinref: usize,
    pub vertices: Vec<MdlVertexRef>,
}

#[derive(Debug, Clone)]
pub struct MdlSubModel {
    pub name: String,
    pub meshes: Vec<MdlMesh>,
    /// Normal number 0 and its bone. An additive entity (`kRenderTransAdd`) reflects with it
    /// everywhere (`R_StudioDrawPoints`, `hw.dll` `0x101f4b60`).
    pub normal_zero: Vec3,
    pub normal_zero_bone: u8,
}

#[derive(Debug, Clone)]
pub struct MdlBodyPart {
    pub name: String,
    pub submodels: Vec<MdlSubModel>,
}

/// Complete parsed GoldSrc StudioModel v10.
#[derive(Debug, Clone)]
pub struct StudioModel {
    pub name: String,
    pub bones: Vec<MdlBone>,
    pub controllers: Vec<MdlBoneController>,
    pub attachments: Vec<MdlAttachment>,
    pub hitboxes: Vec<MdlHitbox>,
    pub sequences: Vec<MdlSequence>,
    pub seq_groups: Vec<MdlSeqGroup>,
    pub textures: Vec<MdlTexture>,
    pub skin_families: Vec<Vec<usize>>,
    pub bodyparts: Vec<MdlBodyPart>,
}

/// Parameters for full GoldSrc studio bone evaluation (blending, controllers, gait split, transitions).
#[derive(Debug, Clone, Copy)]
pub struct BoneEvalParams {
    pub sequence: usize,
    pub frame: f32,
    /// Not read: `frame` is already wrapped by the time a pose is made.
    pub loop_anim: bool,
    pub blending: [u8; 2],
    pub controller: [u8; 4],
    pub mouth: u8,
    /// Optional previous sequence `(seq, frame, loop_anim, weight)` where `weight` decays 1 -> 0.
    pub prev_sequence: Option<(usize, f32, bool, f32)>,
    /// Optional lower-body player gait sequence `(gait_seq, gait_frame)`.
    pub gait: Option<(usize, f32)>,
}

/// The poses of the sequences that make up a pose, kept to use their memory again.
#[derive(Default)]
pub struct PoseScratch {
    pose: Vec<(Vec3, Quat)>,
    other: Vec<(Vec3, Quat)>,
}

/// Sequence `walk` of the player models.
const GAIT_WALK: usize = 3;

/// Whether the legs of a player come from the gait: not for swimming (8, 9) and dying (101 up).
fn has_gait_legs(sequence: usize) -> bool {
    sequence < 101 && !matches!(sequence, 8 | 9)
}

/// `StudioSlerpBones`: `a` blended towards `b` by `s`.
fn blend_bones(a: (Vec3, Quat), b: (Vec3, Quat), s: f32) -> (Vec3, Quat) {
    (a.0.lerp(b.0, s), a.1.slerp(b.1, s))
}

/// The first of the two columns (or rows) of a 3x3 grid that a blend lies between, and the share
/// of the second one. The middle is at 127.
fn nine_blend_axis(blend: u8) -> (usize, f32) {
    let (cell, rest) = if blend > 127 {
        (1, blend - 127)
    } else {
        (0, blend)
    };
    (cell, (2.0 * f32::from(rest) / 255.0).min(1.0))
}

impl Default for BoneEvalParams {
    fn default() -> Self {
        Self {
            sequence: 0,
            frame: 0.0,
            loop_anim: true,
            blending: [0, 0],
            controller: [127, 127, 127, 127],
            mouth: 0,
            prev_sequence: None,
            gait: None,
        }
    }
}

impl StudioModel {
    /// Load a `.mdl` file from VFS (automatically loading companion `*T.mdl` textures and external `IDSQ` sequence groups).
    pub fn load(vfs: &Vfs, rel_path: &str) -> Result<Self, MdlError> {
        let data = vfs.read_bytes(rel_path)?;
        let mut model = Self::parse(&data)?;

        // Some GoldSrc models split textures into `<name>T.mdl`
        if model.textures.is_empty()
            && let Some(stem) = strip_mdl_extension(rel_path)
        {
            let ext = &rel_path[stem.len()..];
            let tex_bytes = ["t", "T"]
                .iter()
                .flat_map(|t| [format!("{stem}{t}{ext}"), format!("{stem}{t}.mdl")])
                .find_map(|p| vfs.read_bytes(&p).ok());
            if let Some(tex_bytes) = tex_bytes
                && let Ok((texs, families)) = Self::parse_textures_only(&tex_bytes)
            {
                model.textures = texs;
                model.skin_families = families;
                let base_skin = model
                    .skin_families
                    .first()
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                remap_mesh_textures(&mut model.bodyparts, base_skin, &model.textures);
            }
        }

        // Load external IDSQ sequence groups (*01.mdl, etc.) if present.
        if model.seq_groups.len() > 1 {
            let num_bones = model.bones.len();
            // One allowance for every external group: their sequences may share animation data.
            let mut group_budget = DecodeBudget::default();
            let stem = strip_mdl_extension(rel_path).unwrap_or(rel_path);
            for g in 1..model.seq_groups.len() {
                let sg_name = model.seq_groups[g].name.replace('\\', "/");
                let candidate_a = sg_name.trim_start_matches('/').to_string();
                let candidate_b = format!("{stem}{g:02}.mdl");
                let bytes = (!candidate_a.is_empty())
                    .then(|| vfs.read_bytes(&candidate_a).ok())
                    .flatten()
                    .or_else(|| vfs.read_bytes(&candidate_b).ok());
                let Some(seq_bytes) = bytes else {
                    continue;
                };
                if seq_bytes.len() < 8
                    || &seq_bytes[0..4] != IDSQ_MAGIC
                    || read_i32(&seq_bytes, 4).unwrap_or(0) != MDL_VERSION
                {
                    continue;
                }
                for seq in &mut model.sequences {
                    if seq.seqgroup == g as i32 && seq.anim_index > 0 {
                        let blends = decode_sequence_blends_budgeted(
                            &seq_bytes,
                            seq.anim_index,
                            num_bones,
                            seq.num_frames,
                            seq.num_blends,
                            &mut group_budget,
                        )
                        .unwrap_or_default();
                        if !blends.is_empty() {
                            seq.bone_anims = blends[0].clone();
                            seq.blends = blends;
                        }
                    }
                }
            }
        }

        Ok(model)
    }

    pub fn parse(data: &[u8]) -> Result<Self, MdlError> {
        if data.len() < 244 || &data[0..4] != MDL_MAGIC {
            return Err(MdlError::InvalidHeader);
        }
        let version = read_i32(data, 4)?;
        if version != MDL_VERSION {
            return Err(MdlError::InvalidHeader);
        }

        let name = read_cstr(&data[8..72]);
        let num_bones = read_i32(data, 140)?.max(0) as usize;
        let bone_index = read_i32(data, 144)?.max(0) as usize;
        let num_controllers = read_i32(data, 148)?.max(0) as usize;
        let controller_index = read_i32(data, 152)?.max(0) as usize;
        let num_hitboxes = read_i32(data, 156)?.max(0) as usize;
        let hitbox_index = read_i32(data, 160)?.max(0) as usize;
        let num_seq = read_i32(data, 164)?.max(0) as usize;
        let seq_index = read_i32(data, 168)?.max(0) as usize;
        let num_seqgroups = read_i32(data, 172)?.max(0) as usize;
        let seqgroup_index = read_i32(data, 176)?.max(0) as usize;
        let num_textures = read_i32(data, 180)?.max(0) as usize;
        let texture_index = read_i32(data, 184)?.max(0) as usize;
        let num_skinref = read_i32(data, 192)?.max(0) as usize;
        let num_skinfamilies = read_i32(data, 196)?.max(0).max(1) as usize;
        let skin_index = read_i32(data, 200)?.max(0) as usize;
        let num_bodyparts = read_i32(data, 204)?.max(0) as usize;
        let bodypart_index = read_i32(data, 208)?.max(0) as usize;
        let num_attachments = read_i32(data, 212)?.max(0) as usize;
        let attachment_index = read_i32(data, 216)?.max(0) as usize;

        // Header counts come from a downloaded file: every table must lie inside it before any
        // capacity is reserved or any offset is computed (GAP-293; `wasm32` has a 32-bit usize).
        if num_bones > MAX_PARSED_BONES || num_seq > MAX_PARSED_SEQUENCES {
            return Err(MdlError::TooLarge("bone or sequence count"));
        }
        let len = data.len();
        for (index, count, stride, need, what) in [
            (bone_index, num_bones, 112, 112, "bones"),
            (controller_index, num_controllers, 24, 24, "bonecontrollers"),
            (attachment_index, num_attachments, 88, 52, "attachments"),
            (hitbox_index, num_hitboxes, 32, 32, "hitboxes"),
            (seq_index, num_seq, 176, 176, "sequences"),
            (bodypart_index, num_bodyparts, 76, 76, "bodyparts"),
        ] {
            if !bounds::elems_fit(len, index, count, stride, need) {
                return Err(MdlError::Truncated(what));
            }
        }
        let mut budget = DecodeBudget::default();

        // 1. Bones & Bone Controllers
        let mut bones = Vec::with_capacity(num_bones);
        for i in 0..num_bones {
            let base = bone_index + i * 112;
            if base + 112 > data.len() {
                return Err(MdlError::Truncated("bones"));
            }
            let mut bonecontroller = [-1i32; 6];
            for (c, slot) in bonecontroller.iter_mut().enumerate() {
                *slot = read_i32(data, base + 40 + c * 4)?;
            }
            bones.push(MdlBone {
                name: read_cstr(&data[base..base + 32]),
                parent: read_i32(data, base + 32)?,
                bonecontroller,
                default_pos: Vec3::new(
                    read_f32(data, base + 64)?,
                    read_f32(data, base + 68)?,
                    read_f32(data, base + 72)?,
                ),
                default_rot: Vec3::new(
                    read_f32(data, base + 76)?,
                    read_f32(data, base + 80)?,
                    read_f32(data, base + 84)?,
                ),
                pos_scale: Vec3::new(
                    read_f32(data, base + 88)?,
                    read_f32(data, base + 92)?,
                    read_f32(data, base + 96)?,
                ),
                rot_scale: Vec3::new(
                    read_f32(data, base + 100)?,
                    read_f32(data, base + 104)?,
                    read_f32(data, base + 108)?,
                ),
            });
        }

        let mut controllers = Vec::with_capacity(num_controllers);
        for i in 0..num_controllers {
            let base = controller_index + i * 24;
            if base + 24 > data.len() {
                return Err(MdlError::Truncated("bonecontrollers"));
            }
            controllers.push(MdlBoneController {
                bone: read_i32(data, base)?,
                kind: read_i32(data, base + 4)?,
                start: read_f32(data, base + 8)?,
                end: read_f32(data, base + 12)?,
                rest: read_i32(data, base + 16)?,
                index: read_i32(data, base + 20)?,
            });
        }

        // Attachments
        let mut attachments = Vec::with_capacity(num_attachments);
        for i in 0..num_attachments {
            let base = attachment_index + i * 88;
            if base + 52 > data.len() {
                return Err(MdlError::Truncated("attachments"));
            }
            attachments.push(MdlAttachment {
                name: read_cstr(&data[base..base + 32]),
                att_type: read_i32(data, base + 32)?,
                bone: read_i32(data, base + 36)?
                    .max(0)
                    .min(bones.len().saturating_sub(1) as i32) as usize,
                org: Vec3::new(
                    read_f32(data, base + 40)?,
                    read_f32(data, base + 44)?,
                    read_f32(data, base + 48)?,
                ),
            });
        }

        // 2. Hitboxes
        let mut hitboxes = Vec::with_capacity(num_hitboxes);
        for i in 0..num_hitboxes {
            let base = hitbox_index + i * 32;
            if base + 32 > data.len() {
                return Err(MdlError::Truncated("hitboxes"));
            }
            let bone = read_i32(data, base)?.max(0) as usize;
            let group = read_i32(data, base + 4)?;
            let bbmin = Vec3::new(
                read_f32(data, base + 8)?,
                read_f32(data, base + 12)?,
                read_f32(data, base + 16)?,
            );
            let bbmax = Vec3::new(
                read_f32(data, base + 20)?,
                read_f32(data, base + 24)?,
                read_f32(data, base + 28)?,
            );
            hitboxes.push(MdlHitbox {
                bone: bone.min(bones.len().saturating_sub(1)),
                group,
                bbmin,
                bbmax,
            });
        }

        // 3. Textures & skin families
        let (textures, skin_families) = parse_textures_and_skins(
            data,
            num_textures,
            texture_index,
            num_skinref,
            num_skinfamilies,
            skin_index,
            &mut budget,
        )?;
        let skin_table = skin_families.first().map(Vec::as_slice).unwrap_or(&[]);

        // Sequence groups
        let mut seq_groups = Vec::with_capacity(bounds::capacity(len, num_seqgroups, 104));
        for i in 0..num_seqgroups {
            let base = seqgroup_index + i * 104;
            if base + 96 > data.len() {
                break;
            }
            seq_groups.push(MdlSeqGroup {
                label: read_cstr(&data[base..base + 32]),
                name: read_cstr(&data[base + 32..base + 96]),
            });
        }

        // 4. Sequences, Events, & RLE animations (all blends)
        let mut sequences = Vec::with_capacity(num_seq);
        let mut motion_metas = Vec::with_capacity(num_seq);
        for i in 0..num_seq {
            let base = seq_index + i * 176;
            if base + 176 > data.len() {
                return Err(MdlError::Truncated("sequences"));
            }
            let label = read_cstr(&data[base..base + 32]);
            let fps = read_f32(data, base + 32)?.max(1.0);
            let flags = read_i32(data, base + 36)?;
            let num_events = read_i32(data, base + 48)?.max(0) as usize;
            let event_index = read_i32(data, base + 52)?.max(0) as usize;
            let num_frames = read_i32(data, base + 56)?.max(1) as usize;
            let motiontype = read_i32(data, base + 68)?;
            let motionbone = read_i32(data, base + 72)?;
            let linearmovement = Vec3::new(
                read_f32(data, base + 76)?,
                read_f32(data, base + 80)?,
                read_f32(data, base + 84)?,
            );
            let bbmin = Vec3::new(
                read_f32(data, base + 96)?,
                read_f32(data, base + 100)?,
                read_f32(data, base + 104)?,
            );
            let bbmax = Vec3::new(
                read_f32(data, base + 108)?,
                read_f32(data, base + 112)?,
                read_f32(data, base + 116)?,
            );
            let num_blends = read_i32(data, base + 120)?.max(1) as usize;
            let anim_index = read_i32(data, base + 124)?.max(0) as usize;
            let blend_type = [read_i32(data, base + 128)?, read_i32(data, base + 132)?];
            let blend_start = [read_f32(data, base + 136)?, read_f32(data, base + 140)?];
            let blend_end = [read_f32(data, base + 144)?, read_f32(data, base + 148)?];
            let seqgroup = read_i32(data, base + 156)?;
            motion_metas.push(SeqMotionMeta {
                motiontype,
                motionbone,
                linearmovement,
                bbmin,
                bbmax,
            });

            // The events present in the file; sequences may point at one shared table.
            let present_events = len
                .checked_sub(event_index)
                .map_or(0, |room| (room / 76).min(num_events));
            if !budget.take_events(present_events) {
                return Err(MdlError::TooLarge("sequence event total"));
            }
            // MDL-1: reserve only `present_events` (already charged to `budget`), never
            // `bounds::capacity(len, num_events, 76)` which ignores `event_index` and can OOM.
            let mut events = Vec::with_capacity(present_events);
            for e in 0..present_events {
                let eb = event_index + e * 76;
                if eb + 76 > data.len() {
                    break;
                }
                events.push(MdlSeqEvent {
                    frame: read_i32(data, eb)?,
                    event: read_i32(data, eb + 4)?,
                    ev_type: read_i32(data, eb + 8)?,
                    options: read_cstr(&data[eb + 12..eb + 76]),
                });
            }

            let blends = if seqgroup == 0 && anim_index > 0 {
                decode_sequence_blends_budgeted(
                    data,
                    anim_index,
                    num_bones,
                    num_frames,
                    num_blends,
                    &mut budget,
                )?
            } else {
                Vec::new()
            };
            let bone_anims = blends.first().cloned().unwrap_or_default();

            sequences.push(MdlSequence {
                label,
                fps,
                flags,
                num_frames,
                num_blends,
                blend_type,
                blend_start,
                blend_end,
                seqgroup,
                anim_index,
                events,
                bone_anims,
                blends,
            });
        }

        // 5. Bodyparts -> Submodels -> Meshes (triangle strips & fans)
        let mut bodyparts = Vec::with_capacity(num_bodyparts);
        for bp in 0..num_bodyparts {
            let bp_base = bodypart_index + bp * 76;
            if bp_base + 76 > data.len() {
                return Err(MdlError::Truncated("bodyparts"));
            }
            let bp_name = read_cstr(&data[bp_base..bp_base + 64]);
            let num_models = read_i32(data, bp_base + 64)?.max(0) as usize;
            let model_index = read_i32(data, bp_base + 72)?.max(0) as usize;

            if !bounds::elems_fit(len, model_index, num_models, 112, 112) {
                return Err(MdlError::Truncated("submodel"));
            }
            for _ in 0..num_models {
                if !budget.take_submodel() {
                    return Err(MdlError::TooLarge("submodel total"));
                }
            }
            let mut submodels = Vec::with_capacity(num_models);
            for m in 0..num_models {
                let m_base = model_index + m * 112;
                if m_base + 112 > data.len() {
                    return Err(MdlError::Truncated("submodel"));
                }
                let m_name = read_cstr(&data[m_base..m_base + 64]);
                let num_mesh = read_i32(data, m_base + 72)?.max(0) as usize;
                let mesh_index = read_i32(data, m_base + 76)?.max(0) as usize;
                let num_verts = read_i32(data, m_base + 80)?.max(0) as usize;
                let vert_info_idx = read_i32(data, m_base + 84)?.max(0) as usize;
                let vert_idx = read_i32(data, m_base + 88)?.max(0) as usize;
                let num_norms = read_i32(data, m_base + 92)?.max(0) as usize;
                let norm_info_idx = read_i32(data, m_base + 96)?.max(0) as usize;
                let norm_idx = read_i32(data, m_base + 100)?.max(0) as usize;

                if !bounds::elems_fit(len, vert_idx, num_verts, 12, 12) {
                    return Err(MdlError::Truncated("model vertices"));
                }
                if !bounds::elems_fit(len, norm_idx, num_norms, 12, 12) {
                    return Err(MdlError::Truncated("model normals"));
                }
                if !bounds::elems_fit(len, mesh_index, num_mesh, 20, 20) {
                    return Err(MdlError::Truncated("mesh header"));
                }
                if !budget.take_geometry(num_verts.saturating_add(num_norms)) {
                    return Err(MdlError::TooLarge("model vertex and normal total"));
                }
                let mut verts = Vec::with_capacity(num_verts);
                for v in 0..num_verts {
                    let off = vert_idx + v * 12;
                    if off + 12 > data.len() {
                        return Err(MdlError::Truncated("model vertices"));
                    }
                    verts.push(Vec3::new(
                        read_f32(data, off)?,
                        read_f32(data, off + 4)?,
                        read_f32(data, off + 8)?,
                    ));
                }

                let mut vert_bones = Vec::with_capacity(num_verts);
                for v in 0..num_verts {
                    vert_bones.push(data.get(vert_info_idx + v).copied().unwrap_or(0));
                }

                let mut norms = Vec::with_capacity(num_norms);
                for n in 0..num_norms {
                    let off = norm_idx + n * 12;
                    if off + 12 > data.len() {
                        return Err(MdlError::Truncated("model normals"));
                    }
                    norms.push(Vec3::new(
                        read_f32(data, off)?,
                        read_f32(data, off + 4)?,
                        read_f32(data, off + 8)?,
                    ));
                }

                let mut norm_bones = Vec::with_capacity(num_norms);
                for n in 0..num_norms {
                    norm_bones.push(data.get(norm_info_idx + n).copied().unwrap_or(0));
                }

                let mut first_norms = vec![None; num_verts];
                let mut meshes = Vec::with_capacity(num_mesh);
                for mi in 0..num_mesh {
                    let me_base = mesh_index + mi * 20;
                    if me_base + 20 > data.len() {
                        return Err(MdlError::Truncated("mesh header"));
                    }
                    let tri_index = read_i32(data, me_base + 4)?.max(0) as usize;
                    let skinref = read_i32(data, me_base + 8)?.max(0) as usize;
                    let tex_idx = skin_table.get(skinref).copied().unwrap_or(skinref);
                    let (inv_w, inv_h) = textures
                        .get(tex_idx)
                        .map(|t| (1.0 / t.width.max(1) as f32, 1.0 / t.height.max(1) as f32))
                        .unwrap_or((1.0 / 64.0, 1.0 / 64.0));

                    if !budget.take_mesh() {
                        return Err(MdlError::TooLarge("mesh count"));
                    }
                    let tri_verts = decode_mesh_tristrips(
                        data,
                        tri_index,
                        &verts,
                        &vert_bones,
                        &norms,
                        &norm_bones,
                        &mut first_norms,
                        inv_w,
                        inv_h,
                        &mut budget,
                    )?;
                    meshes.push(MdlMesh {
                        texture_index: tex_idx,
                        skinref,
                        vertices: tri_verts,
                    });
                }

                submodels.push(MdlSubModel {
                    name: m_name,
                    meshes,
                    normal_zero: norms.first().copied().unwrap_or(Vec3::Z),
                    normal_zero_bone: norm_bones.first().copied().unwrap_or(0),
                });
            }

            bodyparts.push(MdlBodyPart {
                name: bp_name,
                submodels,
            });
        }

        let first_ai = sequences.first().map_or(0, |s| s.anim_index);
        let last_ai = sequences.last().map_or(0, |s| s.anim_index);
        let fp = mdl_motion_fingerprint(&name, bones.len(), sequences.len(), first_ai, last_ai);
        if let Ok(mut cache) = SEQ_MOTION_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
        {
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(fp, motion_metas);
        }

        Ok(Self {
            name,
            bones,
            controllers,
            attachments,
            hitboxes,
            sequences,
            seq_groups,
            textures,
            skin_families,
            bodyparts,
        })
    }

    fn parse_textures_only(data: &[u8]) -> Result<(Vec<MdlTexture>, Vec<Vec<usize>>), MdlError> {
        if data.len() < 244 || &data[0..4] != MDL_MAGIC {
            return Err(MdlError::InvalidHeader);
        }
        let num_textures = read_i32(data, 180)?.max(0) as usize;
        let texture_index = read_i32(data, 184)?.max(0) as usize;
        let num_skinref = read_i32(data, 192)?.max(0) as usize;
        let num_skinfamilies = read_i32(data, 196)?.max(0).max(1) as usize;
        let skin_index = read_i32(data, 200)?.max(0) as usize;
        parse_textures_and_skins(
            data,
            num_textures,
            texture_index,
            num_skinref,
            num_skinfamilies,
            skin_index,
            &mut DecodeBudget::default(),
        )
    }

    /// Resolve a mesh texture index for a given entity `skin` family and mesh `skinref`.
    pub fn resolve_skin_texture(&self, skin: i32, skinref: usize) -> usize {
        // GoldSrc `R_StudioSetupSkin`: `if (skin >= numskinfamilies) skin = 0`.
        if !self.skin_families.is_empty() && skin > 0 && (skin as usize) < self.skin_families.len()
        {
            let fam_idx = skin as usize;
            if let Some(&idx) = self.skin_families[fam_idx].get(skinref) {
                return idx;
            }
        }
        self.skin_families
            .first()
            .and_then(|row| row.get(skinref).copied())
            .unwrap_or(skinref)
    }

    /// Find sequence index by case-insensitive substring (e.g. `"idle"`, `"shoot"`, `"reload"`, `"draw"`).
    pub fn find_sequence(&self, needle: &str) -> Option<usize> {
        let lower = needle.to_ascii_lowercase();
        self.sequences
            .iter()
            .position(|s| s.label.to_ascii_lowercase() == lower)
            .or_else(|| {
                self.sequences
                    .iter()
                    .position(|s| s.label.to_ascii_lowercase().contains(&lower))
            })
    }

    /// Evaluate hierarchical bone matrices in model space for `(sequence_idx, frame)` with linear interpolation.
    pub fn evaluate_bones(&self, seq_idx: usize, frame_time: f32) -> Vec<Mat4> {
        self.evaluate_bones_ex(seq_idx, frame_time, true)
    }

    /// Evaluate hierarchical bone matrices with optional clamping (`loop_anim = false` for death corpses).
    pub fn evaluate_bones_ex(&self, seq_idx: usize, frame_time: f32, loop_anim: bool) -> Vec<Mat4> {
        let n = self.bones.len();
        let mut world = vec![Mat4::IDENTITY; n];
        let seq = self.sequences.get(seq_idx);

        let (f0, f1, frac) = if let Some(s) = seq {
            let nf = s.num_frames.max(1);
            if nf <= 1 {
                (0, 0, 0.0)
            } else if loop_anim {
                // A looping studio sequence repeats every `numframes - 1` frames: its last frame
                // equals the first (`R_StudioEstimateFrame`, Xash3D FWGS `ref/gl/gl_studio.c`,
                // read 2026-11-23).
                let period = (nf - 1) as f32;
                let f_wrapped = frame_time.rem_euclid(period);
                let i0 = (f_wrapped.floor() as usize).min(nf - 2);
                (i0, i0 + 1, f_wrapped - f_wrapped.floor())
            } else {
                let f_clamped = frame_time.clamp(0.0, (nf - 1) as f32);
                let i0 = (f_clamped.floor() as usize).min(nf - 1);
                let i1 = (i0 + 1).min(nf - 1);
                (i0, i1, f_clamped - f_clamped.floor())
            }
        } else {
            (0, 0, 0.0)
        };

        for (i, bone) in self.bones.iter().enumerate() {
            let (pos, quat) = if let Some(anim) = seq.and_then(|s| s.bone_anims.get(i))
                && !anim.frames.is_empty()
            {
                let v0 = anim.frames[f0.min(anim.frames.len() - 1)];
                let v1 = anim.frames[f1.min(anim.frames.len() - 1)];

                let p0 = bone.default_pos + Vec3::new(v0[0], v0[1], v0[2]) * bone.pos_scale;
                let p1 = bone.default_pos + Vec3::new(v1[0], v1[1], v1[2]) * bone.pos_scale;
                let pos = p0.lerp(p1, frac);

                let r0 = bone.default_rot + Vec3::new(v0[3], v0[4], v0[5]) * bone.rot_scale;
                let r1 = bone.default_rot + Vec3::new(v1[3], v1[4], v1[5]) * bone.rot_scale;
                let q0 = goldsrc_angle_quat(r0);
                let q1 = goldsrc_angle_quat(r1);
                let quat = q0.slerp(q1, frac);
                (pos, quat)
            } else {
                (bone.default_pos, goldsrc_angle_quat(bone.default_rot))
            };

            let local = Mat4::from_rotation_translation(quat, pos);
            world[i] = if bone.parent >= 0 && (bone.parent as usize) < i {
                world[bone.parent as usize] * local
            } else {
                local
            };
        }

        world
    }

    /// Look up the parsed `mstudioseqdesc_t` motion & bounding-box metadata for `seq_idx`
    /// (`motiontype`, `motionbone`, `linearmovement`, `bbmin`, `bbmax`).
    pub fn sequence_motion_meta(&self, seq_idx: usize) -> Option<SeqMotionMeta> {
        let first_ai = self.sequences.first().map_or(0, |s| s.anim_index);
        let last_ai = self.sequences.last().map_or(0, |s| s.anim_index);
        let fp = mdl_motion_fingerprint(
            &self.name,
            self.bones.len(),
            self.sequences.len(),
            first_ai,
            last_ai,
        );
        let cache = SEQ_MOTION_CACHE.get()?.lock().ok()?;
        cache.get(&fp)?.get(seq_idx).copied()
    }

    /// Returns the index of `"Bip01 Pelvis"` on a player rig, if present.
    pub fn pelvis_bone_index(&self) -> Option<usize> {
        self.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("Bip01 Pelvis"))
    }

    /// The bone whose position a sequence sets to 0 and on which axes: `STUDIO_X`, `STUDIO_Y` and
    /// `STUDIO_Z` only (`client.dll` `0x10066910`). The walks of the players have `STUDIO_LX`:
    /// their root stays where the animation puts it.
    pub fn motion_zero_axes(&self, seq_idx: usize) -> Option<(usize, [bool; 3])> {
        let meta = self.sequence_motion_meta(seq_idx)?;
        let axes = [STUDIO_X, STUDIO_Y, STUDIO_Z].map(|axis| meta.motiontype & axis != 0);
        let bone = usize::try_from(meta.motionbone).ok()?;
        (axes.contains(&true) && bone < self.bones.len()).then_some((bone, axes))
    }

    /// [`StudioModel::evaluate_bones_into`] for all bones.
    pub fn evaluate_bones_full(&self, params: &BoneEvalParams) -> Vec<Mat4> {
        self.evaluate_bones_full_ex(params, None)
    }

    /// [`StudioModel::evaluate_bones_into`] for all bones.
    pub fn evaluate_bones_full_ex(
        &self,
        params: &BoneEvalParams,
        prev_seq_blending: Option<[u8; 2]>,
    ) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.bones.len()];
        self.evaluate_bones_into(
            params,
            prev_seq_blending,
            &mut |root| root,
            &mut PoseScratch::default(),
            &mut world,
        );
        world
    }

    /// The matrices of as many bones as `world` holds, and their number: `StudioSetupBones` of
    /// the game's own player renderer (`client.dll` `0x1004bf00`) when `gait` is set, of the base
    /// class (`0x10068ab0`) otherwise.
    ///
    /// `prev_seq_blending` is what `prev_sequence` is blended with, `params.blending` if `None`.
    /// A player always uses the current one: `0x1004aed0` writes it to both places.
    ///
    /// `root_fx` changes the matrix of each bone without a parent (`StudioFxTransform`), and with
    /// it all that hangs on that bone.
    pub fn evaluate_bones_into(
        &self,
        params: &BoneEvalParams,
        prev_seq_blending: Option<[u8; 2]>,
        root_fx: &mut dyn FnMut(Mat4) -> Mat4,
        scratch: &mut PoseScratch,
        world: &mut [Mat4],
    ) -> usize {
        let n = self.bones.len().min(world.len());
        let adj = self.compute_controller_adj(&params.controller, params.mouth);
        let mut blending = params.blending;
        let mut prev_blending = prev_seq_blending.unwrap_or(blending);
        if let Some((gait, _)) = params.gait {
            if gait == GAIT_WALK {
                blending[0] = blending[0].saturating_sub(26);
            }
            prev_blending = blending;
        }
        let PoseScratch { pose, other } = scratch;
        self.eval_sequence_pose(params.sequence, params.frame, blending, &adj, n, pose);
        if let Some((sequence, frame, _, weight)) = params.prev_sequence
            && weight > 0.0
        {
            self.eval_sequence_pose(sequence, frame, prev_blending, &adj, n, other);
            for (bone, prev) in pose.iter_mut().zip(other.iter()) {
                *bone = blend_bones(*bone, *prev, weight.min(1.0));
            }
        }
        if let Some((gait, frame)) = params.gait
            && has_gait_legs(params.sequence)
        {
            self.eval_sequence_pose(gait, frame, [0, 0], &adj, n, other);
            let mut copy = true;
            for (i, bone) in self.bones.iter().take(n).enumerate() {
                if bone.name == "Bip01 Spine" {
                    copy = false;
                    continue;
                }
                copy |= usize::try_from(bone.parent)
                    .ok()
                    .and_then(|parent| self.bones.get(parent))
                    .is_some_and(|parent| parent.name == "Bip01 Pelvis");
                if copy {
                    pose[i] = other[i];
                }
            }
        }
        for (i, bone) in self.bones.iter().take(n).enumerate() {
            let (pos, quat) = pose[i];
            let local = Mat4::from_rotation_translation(quat, pos);
            world[i] = if bone.parent >= 0 && (bone.parent as usize) < i {
                world[bone.parent as usize] * local
            } else {
                root_fx(local)
            };
        }
        n
    }

    /// Transform the model's up to 4 attachment points into world space given `entity_transform`
    /// and evaluated bone matrices.
    pub fn evaluate_attachments(&self, entity_transform: Mat4, bones: &[Mat4]) -> [Vec3; 4] {
        let origin = entity_transform.transform_point3(Vec3::ZERO);
        let mut out = [origin; 4];
        for (i, att) in self.attachments.iter().take(4).enumerate() {
            let bm = bones.get(att.bone).copied().unwrap_or(Mat4::IDENTITY);
            out[i] = (entity_transform * bm).transform_point3(att.org);
        }
        out
    }

    /// Compute per-controller-slot (`0..controllers.len()`) bone controller adjustments matching
    /// GoldSrc `StudioCalcBoneAdj`: rotational controllers (`STUDIO_XR|YR|ZR`) are converted from
    /// degrees to radians so they are added directly after `rot_scale`.
    pub fn compute_controller_adj(&self, controller: &[u8; 4], mouth: u8) -> [f32; 8] {
        let mut adj = [0.0f32; 8];
        for (slot, ctrl) in self.controllers.iter().take(8).enumerate() {
            let value = if ctrl.index > 3 {
                // Controller 4 and up is the mouth: `mouthopen / 64`, clamped to 1.
                let t = (f32::from(mouth) / 64.0).min(1.0);
                (1.0 - t) * ctrl.start + t * ctrl.end
            } else if let Some(&raw) = usize::try_from(ctrl.index)
                .ok()
                .and_then(|idx| controller.get(idx))
            {
                if (ctrl.kind & STUDIO_RLOOP) != 0 {
                    f32::from(raw) * (360.0 / 256.0) + ctrl.start
                } else {
                    let t = (f32::from(raw) / 255.0).clamp(0.0, 1.0);
                    (1.0 - t) * ctrl.start + t * ctrl.end
                }
            } else {
                continue;
            };
            // `switch (type & STUDIO_TYPES)`: only the six exact X/Y/Z and XR/YR/ZR types write
            // `adj[j]`; the rotational ones convert degrees to radians here.
            match ctrl.kind & STUDIO_TYPES {
                STUDIO_XR | STUDIO_YR | STUDIO_ZR => {
                    adj[slot] = value * (std::f32::consts::PI / 180.0);
                }
                STUDIO_X | STUDIO_Y | STUDIO_Z => adj[slot] = value,
                _ => {}
            }
        }
        adj
    }

    /// `StudioCalcRotations` (`client.dll` `0x10066910`) of the first `n` bones, with the blends
    /// of the sequence: 3x3 for nine of them (`0x1004bf00`), else the first two, or two pairs of
    /// four (`0x10068ab0`).
    fn eval_sequence_pose(
        &self,
        seq_idx: usize,
        frame: f32,
        blending: [u8; 2],
        adj: &[f32; 8],
        n: usize,
        out: &mut Vec<(Vec3, Quat)>,
    ) {
        let seq = self.sequences.get(seq_idx);
        let last = seq.map_or(0, |s| s.num_frames.saturating_sub(1));
        // A frame past the end is frame 0; the caller has wrapped it.
        let frame = if (0.0..=last as f32).contains(&frame) {
            frame
        } else {
            0.0
        };
        let f0 = frame as usize;
        let f1 = (f0 + 1).min(last);
        let frac = frame - f0 as f32;

        let sample_blend = |blend: &[MdlBoneAnim], i: usize| -> (Vec3, Quat) {
            let bone = &self.bones[i];
            let mut adjust = [0.0; 6];
            for (value, &controller) in adjust.iter_mut().zip(&bone.bonecontroller) {
                if let Some(&a) = usize::try_from(controller).ok().and_then(|c| adj.get(c)) {
                    *value = a;
                }
            }
            let [x, y, z, rx, ry, rz] = adjust;
            let pos = bone.default_pos + Vec3::new(x, y, z);
            let rot = bone.default_rot + Vec3::new(rx, ry, rz);
            let Some(frames) = blend
                .get(i)
                .map(|anim| &anim.frames)
                .filter(|frames| !frames.is_empty())
            else {
                return (pos, goldsrc_angle_quat(rot));
            };
            let at = |frame: usize| {
                let [x, y, z, rx, ry, rz] = frames[frame.min(frames.len() - 1)];
                (
                    pos + Vec3::new(x, y, z) * bone.pos_scale,
                    goldsrc_angle_quat(rot + Vec3::new(rx, ry, rz) * bone.rot_scale),
                )
            };
            blend_bones(at(f0), at(f1), frac)
        };

        out.clear();
        let blends = seq.map(|s| s.blends.as_slice()).unwrap_or(&[]);
        let one = |blend: usize, i: usize| {
            let blend = blends
                .get(blend)
                .or_else(|| seq.map(|s| &s.bone_anims))
                .map_or(&[][..], Vec::as_slice);
            sample_blend(blend, i)
        };
        let share = |b: u8| f32::from(b) / 255.0;
        match blends.len() {
            0 | 1 => out.extend((0..n).map(|i| one(0, i))),
            9 => {
                let [(column, x), (row, y)] = blending.map(nine_blend_axis);
                let first = column + 3 * row;
                let pair = |b: usize, i: usize| blend_bones(one(b, i), one(b + 1, i), x);
                out.extend((0..n).map(|i| blend_bones(pair(first, i), pair(first + 3, i), y)));
            }
            count => {
                let [x, y] = blending.map(share);
                let pair = |b: usize, i: usize| blend_bones(one(b, i), one(b + 1, i), x);
                out.extend((0..n).map(|i| {
                    if count == 4 {
                        blend_bones(pair(0, i), pair(2, i), y)
                    } else {
                        pair(0, i)
                    }
                }));
            }
        }
        if let Some((bone, axes)) = self.motion_zero_axes(seq_idx)
            && let Some((pos, _)) = out.get_mut(bone)
        {
            for (axis, zero) in axes.into_iter().enumerate() {
                if zero {
                    pos[axis] = 0.0;
                }
            }
        }
    }

    /// [`StudioModel::merge_bones_into`] with sequence 0 of this model at its first frame.
    pub fn evaluate_bones_merged(&self, parent: &StudioModel, parent_bones: &[Mat4]) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.bones.len()];
        self.merge_bones_into(
            parent,
            parent_bones,
            &BoneEvalParams::default(),
            &mut |root| root,
            &mut PoseScratch::default(),
            &mut world,
        );
        world
    }

    /// The matrices of a model that hangs on the bones of `parent`, as the weapon in the hands of
    /// a player (`StudioMergeBones`, `client.dll` `0x10067d70`), and their number. A bone takes
    /// the matrix of the bone of `parent` with its name; the others move by the sequence of this
    /// model, which `params.sequence` and `params.frame` name. Only its first blend counts.
    /// `root_fx` is for the bones without a parent: see [`StudioModel::evaluate_bones_into`].
    pub fn merge_bones_into(
        &self,
        parent: &StudioModel,
        parent_bones: &[Mat4],
        params: &BoneEvalParams,
        root_fx: &mut dyn FnMut(Mat4) -> Mat4,
        scratch: &mut PoseScratch,
        world: &mut [Mat4],
    ) -> usize {
        let n = self.bones.len().min(world.len());
        let adj = self.compute_controller_adj(&params.controller, params.mouth);
        let pose = &mut scratch.pose;
        self.eval_sequence_pose(params.sequence, params.frame, [0, 0], &adj, n, pose);
        for (i, bone) in self.bones.iter().take(n).enumerate() {
            let same = parent
                .bones
                .iter()
                .position(|other| other.name.eq_ignore_ascii_case(&bone.name));
            world[i] = if let Some(&matrix) = same.and_then(|p| parent_bones.get(p)) {
                matrix
            } else {
                let (pos, quat) = pose[i];
                let local = Mat4::from_rotation_translation(quat, pos);
                if bone.parent >= 0 && (bone.parent as usize) < i {
                    world[bone.parent as usize] * local
                } else {
                    root_fx(local)
                }
            };
        }
        n
    }

    /// Compute the skinned model-space `(min, max)` AABB at `(seq_idx, frame_time)`.
    pub fn skinned_bounds(&self, seq_idx: usize, frame_time: f32) -> (Vec3, Vec3) {
        let bones = self.evaluate_bones(seq_idx, frame_time);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for bp in &self.bodyparts {
            let Some(sub) = bp.submodels.first() else {
                continue;
            };
            for mesh in &sub.meshes {
                for v in &mesh.vertices {
                    let b = bones
                        .get(v.bone as usize)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                    let p = b.transform_point3(v.pos);
                    min = min.min(p);
                    max = max.max(p);
                }
            }
        }
        (min, max)
    }
}

/// Exact Half-Life SDK `AngleQuaternion(rx, ry, rz)` (`Z * Y * X` Euler order).
pub fn goldsrc_angle_quat(rot: Vec3) -> Quat {
    Quat::from_rotation_z(rot.z) * Quat::from_rotation_y(rot.y) * Quat::from_rotation_x(rot.x)
}

/// Expands the run-length animation of every blend of a sequence into per-frame values. The
/// expansion (`bones * blends * frames` entries of 24 bytes) is charged to `budget` before
/// anything is allocated: all three factors are header values of a downloaded file.
fn decode_sequence_blends_budgeted(
    data: &[u8],
    anim_index: usize,
    num_bones: usize,
    num_frames: usize,
    num_blends: usize,
    budget: &mut DecodeBudget,
) -> Result<Vec<Vec<MdlBoneAnim>>, MdlError> {
    if num_bones == 0 {
        return Ok(Vec::new());
    }
    let blend_stride = num_bones
        .checked_mul(12)
        .ok_or(MdlError::TooLarge("animation table"))?;
    // Blends whose table lies outside the file are dropped, as before.
    let present = if anim_index <= data.len() {
        ((data.len() - anim_index) / blend_stride).min(num_blends)
    } else {
        0
    };
    if !budget.take_anim(num_bones, present, num_frames) {
        return Err(MdlError::TooLarge("animation frame expansion"));
    }
    let mut blends = Vec::with_capacity(present);
    for bl in 0..present {
        let base_off = anim_index + bl * blend_stride;
        let mut bone_anims = Vec::with_capacity(num_bones);
        for b in 0..num_bones {
            let anim_base = base_off + b * 12;
            let mut offsets = [0usize; 6];
            for (ch, slot) in offsets.iter_mut().enumerate() {
                *slot = read_u16(data, anim_base + ch * 2).unwrap_or(0) as usize;
            }
            let mut frames = vec![[0.0f32; 6]; num_frames];
            for (ch, &rel_off) in offsets.iter().enumerate() {
                if rel_off != 0 {
                    let values = anim_channel_values(data, anim_base + rel_off, num_frames, 2048);
                    for (frame_vals, v) in frames.iter_mut().zip(values) {
                        frame_vals[ch] = v;
                    }
                }
            }
            bone_anims.push(MdlBoneAnim { frames });
        }
        blends.push(bone_anims);
    }
    Ok(blends)
}

fn parse_textures_and_skins(
    data: &[u8],
    num_textures: usize,
    texture_index: usize,
    num_skinref: usize,
    num_skinfamilies: usize,
    skin_index: usize,
    budget: &mut DecodeBudget,
) -> Result<(Vec<MdlTexture>, Vec<Vec<usize>>), MdlError> {
    if !bounds::elems_fit(data.len(), texture_index, num_textures, 80, 80) {
        return Err(MdlError::Truncated("texture headers"));
    }
    let mut textures = Vec::with_capacity(num_textures);
    for i in 0..num_textures {
        let base = texture_index + i * 80;
        if base + 80 > data.len() {
            return Err(MdlError::Truncated("texture headers"));
        }
        let name = read_cstr(&data[base..base + 64]);
        let flags = read_i32(data, base + 64)?;
        let width = read_i32(data, base + 68)?.max(1) as usize;
        let height = read_i32(data, base + 72)?.max(1) as usize;
        let pix_off = read_i32(data, base + 76)?.max(0) as usize;

        let pix_count = bounds::image_pixels(width, height)
            .ok_or(MdlError::TooLarge("texture dimensions above 4096"))?;
        let pal_off = pix_off
            .checked_add(pix_count)
            .filter(|&off| bounds::elems_fit(data.len(), off, 256, 3, 3))
            .ok_or(MdlError::Truncated("texture pixels/palette"))?;
        if !budget.take_pixels(pix_count) {
            return Err(MdlError::TooLarge("texture pixel total"));
        }
        let (width, height) = (width as u32, height as u32);
        let indices = &data[pix_off..pal_off];
        let palette = &data[pal_off..pal_off + 256 * 3];
        let masked = (flags & STUDIO_NF_MASKED) != 0;

        let mut rgba = Vec::with_capacity(pix_count * 4);
        for &idx in indices {
            if masked && idx == 255 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let p = (idx as usize) * 3;
                rgba.extend_from_slice(&[palette[p], palette[p + 1], palette[p + 2], 255]);
            }
        }

        textures.push(MdlTexture {
            name,
            width,
            height,
            flags,
            rgba,
        });
    }

    // The skin table is read as far as the file goes. Both counts are header values, so they
    // are clamped to the 16-bit entries the file can still hold (rows past the end are empty
    // and are not kept, so clamping changes nothing a valid file can observe).
    let max_entries = data.len().saturating_sub(skin_index) / 2;
    let num_skinref = num_skinref.min(max_entries);
    let num_skinfamilies = if num_skinref == 0 {
        0
    } else {
        num_skinfamilies.min(max_entries.div_ceil(num_skinref))
    };
    let mut skin_families = Vec::with_capacity(num_skinfamilies);
    for fam in 0..num_skinfamilies {
        let mut row = Vec::with_capacity(num_skinref);
        for i in 0..num_skinref {
            let off = skin_index + (fam * num_skinref + i) * 2;
            if off + 2 <= data.len() {
                row.push(read_u16(data, off)? as usize);
            }
        }
        if !row.is_empty() {
            skin_families.push(row);
        }
    }

    Ok((textures, skin_families))
}

/// Strip a trailing `.mdl` regardless of case (`FOO.MDL`), returning the stem.
fn strip_mdl_extension(path: &str) -> Option<&str> {
    let split = path.len().checked_sub(4)?;
    (path.is_char_boundary(split) && path[split..].eq_ignore_ascii_case(".mdl"))
        .then(|| &path[..split])
}

fn remap_mesh_textures(
    bodyparts: &mut [MdlBodyPart],
    skin_table: &[usize],
    textures: &[MdlTexture],
) {
    for bp in bodyparts {
        for sub in &mut bp.submodels {
            for mesh in &mut sub.meshes {
                let tex_idx = skin_table
                    .get(mesh.skinref)
                    .copied()
                    .unwrap_or(mesh.skinref);
                mesh.texture_index = tex_idx;
                if let Some(tex) = textures.get(tex_idx) {
                    // Rescale UVs if previously scaled with 64x64 placeholder
                    let scale_u = 64.0 / tex.width.max(1) as f32;
                    let scale_v = 64.0 / tex.height.max(1) as f32;
                    for v in &mut mesh.vertices {
                        v.uv[0] *= scale_u;
                        v.uv[1] *= scale_v;
                    }
                }
            }
        }
    }
}

/// The value of one animation channel (`mstudioanimvalue_t` runs starting at `start`) for each of
/// `num_frames` frames, in one pass over the runs. A frame whose run is not found within
/// `max_runs` runs, whose run header is outside the file, or that follows a run of no frames is
/// 0. Reading a frame at a time from the start of the channel (the original walk) costs
/// `frames * runs` steps, which a hostile file turns into minutes of work.
fn anim_channel_values(data: &[u8], start: usize, num_frames: usize, max_runs: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; num_frames];
    let mut ptr = start;
    let mut first = 0usize;
    let mut runs = 0usize;
    while first < num_frames && runs < max_runs {
        let (Some(&valid), Some(&total)) =
            (data.get(ptr), ptr.checked_add(1).and_then(|p| data.get(p)))
        else {
            break;
        };
        let (valid, total) = (usize::from(valid), usize::from(total));
        if total == 0 {
            break;
        }
        runs += 1;
        let end = first.saturating_add(total).min(num_frames);
        for (k, slot) in out[first..end].iter_mut().enumerate() {
            let idx = if valid == 0 { 0 } else { k.min(valid - 1) };
            *slot = read_i16(data, ptr + 2 + idx * 2).map_or(0.0, f32::from);
        }
        first = first.saturating_add(total);
        ptr += (valid + 1) * 2;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn decode_mesh_tristrips(
    data: &[u8],
    mut offset: usize,
    verts: &[Vec3],
    vert_bones: &[u8],
    norms: &[Vec3],
    norm_bones: &[u8],
    first_norms: &mut [Option<usize>],
    inv_w: f32,
    inv_h: f32,
    budget: &mut DecodeBudget,
) -> Result<Vec<MdlVertexRef>, MdlError> {
    let mut out = Vec::new();

    while offset + 2 <= data.len() {
        let cmd = read_i16(data, offset).unwrap_or(0);
        offset += 2;
        if cmd == 0 {
            break;
        }
        let is_fan = cmd < 0;
        let count = cmd.unsigned_abs() as usize;
        if count < 3 || offset + count * 8 > data.len() {
            break;
        }
        // Each strip or fan of `count` vertices emits `3 * (count - 2)` triangle vertices.
        if !budget.take_vertices(3 * (count - 2)) {
            return Err(MdlError::TooLarge("triangle vertex total"));
        }

        let mut strip = Vec::with_capacity(count);
        for _ in 0..count {
            let v_idx = read_i16(data, offset).unwrap_or(0).max(0) as usize;
            let n_idx = read_i16(data, offset + 2).unwrap_or(0).max(0) as usize;
            let s = read_i16(data, offset + 4).unwrap_or(0) as f32;
            let t = read_i16(data, offset + 6).unwrap_or(0) as f32;
            offset += 8;

            let bone = vert_bones.get(v_idx).copied().unwrap_or(0);
            let norm_bone = norm_bones.get(n_idx).copied().unwrap_or(bone);
            let first = match first_norms.get_mut(v_idx) {
                Some(first) => *first.get_or_insert(n_idx),
                None => n_idx,
            };
            strip.push(MdlVertexRef {
                pos: verts.get(v_idx).copied().unwrap_or(Vec3::ZERO),
                normal: norms.get(n_idx).copied().unwrap_or(Vec3::Z),
                bone,
                norm_bone,
                uv: [s * inv_w, t * inv_h],
                first_normal: norms.get(first).copied().unwrap_or(Vec3::Z),
                first_norm_bone: norm_bones.get(first).copied().unwrap_or(bone),
            });
        }

        if is_fan {
            for i in 1..(count - 1) {
                out.push(strip[0]);
                out.push(strip[i + 1]);
                out.push(strip[i]);
            }
        } else {
            for i in 0..(count - 2) {
                if i % 2 == 0 {
                    out.push(strip[i]);
                    out.push(strip[i + 2]);
                    out.push(strip[i + 1]);
                } else {
                    out.push(strip[i]);
                    out.push(strip[i + 1]);
                    out.push(strip[i + 2]);
                }
            }
        }
    }

    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Raw pose data
//
// The server poses a model for hitbox traces exactly as the engine does (ReHLDS
// `r_studio.cpp`): it walks the file's own animation values, with their run-length quirks,
// instead of the per-frame table `StudioModel` decodes for drawing. That needs the file as it
// is, so this part keeps the bytes and the few header fields the walk starts from.
// ---------------------------------------------------------------------------------------------

/// `MAXSTUDIOBONES`: bones the engine's pose arrays hold.
pub const MAXSTUDIOBONES: usize = 128;
/// `MAXSTUDIOCONTROLLERS`: entries of the controller adjustment array.
pub const MAXSTUDIOCONTROLLERS: usize = 8;
/// `STUDIO_NUM_HULLS`: hitboxes the engine's hull arrays hold.
pub const STUDIO_NUM_HULLS: usize = 128;
/// `STUDIO_TRACE_HITBOX`: the model header flag that makes every trace use the hitboxes.
pub const STUDIO_TRACE_HITBOX: i32 = 0x0200;

/// `mstudiobone_t`.
#[derive(Debug, Clone, Copy)]
pub struct RawBone {
    /// `name`: 32 bytes, NUL padded.
    pub name: [u8; 32],
    pub parent: i32,
    /// Controller (index into the adjustment array) of each of the six channels, `-1` for none.
    pub bonecontroller: [i32; 6],
    /// The channel defaults: position (0..3), then rotation (3..6, radians).
    pub value: [f32; 6],
    pub scale: [f32; 6],
}

impl RawBone {
    /// Whether the bone's name is exactly `label` (C's `strcmp(name, label) == 0`: the name
    /// ends at its first NUL).
    pub fn is_named(&self, label: &str) -> bool {
        let len = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        &self.name[..len] == label.as_bytes()
    }
}

/// `mstudiobonecontroller_t`, without the bone.
#[derive(Debug, Clone, Copy)]
pub struct RawController {
    /// `type`: `STUDIO_X` and the like, `STUDIO_RLOOP` for a wrapping one.
    pub kind: i32,
    pub start: f32,
    pub end: f32,
    pub index: i32,
}

/// The part of `mstudioseqdesc_t` a pose needs, and what the game's `LookupSequence`,
/// `LookupActivity` and `GetSequenceInfo` read (`animation.cpp`).
#[derive(Debug, Clone)]
pub struct RawSequence {
    /// `label`, at most 31 characters.
    pub label: String,
    /// `fps`.
    pub fps: f32,
    /// `flags`: `STUDIO_LOOPING` (1) and the like.
    pub flags: i32,
    /// `activity`: an `ACT_*` value, 0 for none.
    pub activity: i32,
    /// `actweight`: the weight of this sequence among those of its activity.
    pub actweight: i32,
    /// `linearmovement`: the distance the sequence moves the model over its length.
    pub linearmovement: [f32; 3],
    pub numframes: i32,
    pub numblends: i32,
    pub blendstart: [f32; 2],
    pub blendend: [f32; 2],
    /// `0` for animations in the file itself; any other group keeps them in its own `IDSQ`
    /// file ([`StudioPoseData::external_groups`], [`StudioPoseData::attach_group`]).
    pub seqgroup: i32,
    /// Byte offset of the animations (`animindex`) in the file of the sequence's group.
    pub animindex: usize,
}

/// `mstudioseqgroup_t`: where the animations of a sequence group live.
#[derive(Debug, Clone)]
pub struct RawSeqGroup {
    pub label: String,
    /// Path of the group's `IDSQ` file (`models/hostage01.mdl`), as the model names it.
    pub name: String,
}

/// Sequence groups the engine's cache array holds (`R_GetAnim` keeps 16 `cache_user_t`).
pub const MAX_SEQ_GROUPS: usize = 16;

/// `mstudiobbox_t`.
#[derive(Debug, Clone, Copy)]
pub struct RawHitbox {
    pub bone: usize,
    pub group: i32,
    pub bbmin: Vec3,
    pub bbmax: Vec3,
}

/// A model as the engine's pose code reads it. Built by [`StudioPoseData::parse`], which
/// refuses a file whose tables do not fit in it, so the accessors may rely on the counts (the
/// animation values themselves are bounds-checked on every read).
#[derive(Debug, Clone)]
pub struct StudioPoseData {
    pub name: String,
    /// `studiohdr_t::flags`.
    pub flags: i32,
    pub bones: Vec<RawBone>,
    pub controllers: Vec<RawController>,
    pub sequences: Vec<RawSequence>,
    pub hitboxes: Vec<RawHitbox>,
    /// `mstudioseqgroup_t` table; entry 0 is the model file itself.
    pub seq_groups: Vec<RawSeqGroup>,
    data: Vec<u8>,
    /// Loaded `IDSQ` files by group number (`None` for group 0, which is `data`, and for a
    /// group not loaded). Always `MAX_SEQ_GROUPS` long.
    group_data: Vec<Option<std::sync::Arc<[u8]>>>,
}

/// The animation bytes of one sequence group: the model file for group 0, the `IDSQ` file for
/// another. `mstudioanim_t` offsets and `mstudioanimvalue_t` positions are relative to it.
#[derive(Debug, Clone, Copy)]
pub struct PoseGroup<'a> {
    data: &'a [u8],
}

impl PoseGroup<'_> {
    /// The six animation offsets (`mstudioanim_t::offset`) of bone `bone` of the blend whose
    /// first `mstudioanim_t` is at byte `anim_base`, and the byte position of that entry (the
    /// offsets are relative to it). `None` when they are outside the file.
    pub fn anim_entry(&self, anim_base: usize, bone: usize) -> Option<(usize, [u16; 6])> {
        let at = anim_base.checked_add(bone.checked_mul(12)?)?;
        let mut offsets = [0u16; 6];
        for (i, slot) in offsets.iter_mut().enumerate() {
            *slot = read_u16(self.data, at.checked_add(i * 2)?).ok()?;
        }
        Some((at, offsets))
    }

    /// The `mstudioanimvalue_t` at byte `pos`: `(num.valid, num.total, value)` (the same two
    /// bytes read three ways, as the union is). `None` outside the file.
    pub fn anim_value(&self, pos: usize) -> Option<(u8, u8, i16)> {
        let bytes = self.data.get(pos..pos.checked_add(2)?)?;
        Some((bytes[0], bytes[1], i16::from_le_bytes([bytes[0], bytes[1]])))
    }
}

/// [`StudioPoseData::body_variations`] of the bytes of a `.mdl` file.
pub fn studio_body_variations(data: &[u8]) -> u32 {
    let (Ok(count), Ok(index)) = (read_i32(data, 204), read_i32(data, 208)) else {
        return 1;
    };
    let (count, index) = (count.max(0) as usize, index.max(0) as usize);
    let mut variations: u32 = 1;
    for part in 0..count.min(32) {
        let models = read_i32(data, index + part * 76 + 64).unwrap_or(1);
        variations = variations.saturating_mul(models.max(1) as u32);
    }
    variations
}

impl StudioPoseData {
    /// `R_StudioBodyVariations` (what `MODEL_FRAMES` answers for a studio model): the product of
    /// the number of submodels of every body part, 1 for a model with none. Reads
    /// `mstudiobodyparts_t::nummodels` (offset 64 of each 76-byte entry) from the header's
    /// body-part table; an entry outside the file counts as 1.
    pub fn body_variations(&self) -> u32 {
        studio_body_variations(&self.data)
    }

    /// `studiohdr_t::min` and `max`: the box the model should move with.
    pub fn movement_box(&self) -> Option<(Vec3, Vec3)> {
        self.box_at(88)
    }

    /// `mstudioseqdesc_t::bbmin` and `bbmax`: the box around one sequence.
    pub fn sequence_box(&self, sequence: usize) -> Option<(Vec3, Vec3)> {
        self.sequences.get(sequence)?;
        let table = usize::try_from(read_i32(&self.data, 168).ok()?).ok()?;
        self.box_at(table.checked_add(sequence * 176 + 96)?)
    }

    fn box_at(&self, at: usize) -> Option<(Vec3, Vec3)> {
        let number = |i: usize| read_f32(&self.data, at.checked_add(i * 4)?).ok();
        let vector = |i| Some(Vec3::new(number(i)?, number(i + 1)?, number(i + 2)?));
        Some((vector(0)?, vector(3)?))
    }

    /// Reads the tables a pose needs from the bytes of a `.mdl` file. Refuses (never panics)
    /// a file that is not IDST v10, is cut short, has more bones or hitboxes than the engine's
    /// arrays hold, a bone whose parent does not come before it, a controller reference
    /// outside the adjustment array, or a hitbox on a bone that does not exist.
    pub fn parse(data: &[u8]) -> Result<Self, MdlError> {
        if data.len() < 244 || &data[0..4] != MDL_MAGIC || read_i32(data, 4)? != MDL_VERSION {
            return Err(MdlError::InvalidHeader);
        }
        let name = read_cstr(&data[8..72]);
        let flags = read_i32(data, 136)?;
        let count = |at: usize| -> Result<usize, MdlError> {
            usize::try_from(read_i32(data, at)?).map_err(|_| MdlError::Truncated("negative count"))
        };
        let num_bones = count(140)?;
        let bone_index = count(144)?;
        let num_controllers = count(148)?;
        let controller_index = count(152)?;
        let num_hitboxes = count(156)?;
        let hitbox_index = count(160)?;
        let num_seq = count(164)?;
        let seq_index = count(168)?;
        let num_seqgroups = count(172)?;
        let seqgroup_index = count(176)?;
        if num_bones > MAXSTUDIOBONES
            || num_controllers > MAXSTUDIOCONTROLLERS
            || num_hitboxes > STUDIO_NUM_HULLS
            || num_seq > 2048
        {
            return Err(MdlError::Truncated("table larger than the engine's"));
        }

        let mut bones = Vec::with_capacity(num_bones);
        for i in 0..num_bones {
            let base = bone_index.saturating_add(i * 112);
            let parent = read_i32(data, base + 32)?;
            if parent < -1 || parent >= i as i32 {
                return Err(MdlError::Truncated("bone parent"));
            }
            let mut name = [0u8; 32];
            name.copy_from_slice(
                data.get(base..base + 32)
                    .ok_or(MdlError::Truncated("bone name"))?,
            );
            let mut bone = RawBone {
                name,
                parent,
                bonecontroller: [-1; 6],
                value: [0.0; 6],
                scale: [0.0; 6],
            };
            for c in 0..6 {
                let controller = read_i32(data, base + 40 + c * 4)?;
                if !(-1..MAXSTUDIOCONTROLLERS as i32).contains(&controller) {
                    return Err(MdlError::Truncated("bone controller"));
                }
                bone.bonecontroller[c] = controller;
                bone.value[c] = read_f32(data, base + 64 + c * 4)?;
                bone.scale[c] = read_f32(data, base + 88 + c * 4)?;
            }
            bones.push(bone);
        }

        let mut controllers = Vec::with_capacity(num_controllers);
        for i in 0..num_controllers {
            let base = controller_index.saturating_add(i * 24);
            let index = read_i32(data, base + 20)?;
            if index < 0 {
                return Err(MdlError::Truncated("controller index"));
            }
            controllers.push(RawController {
                kind: read_i32(data, base + 4)?,
                start: read_f32(data, base + 8)?,
                end: read_f32(data, base + 12)?,
                index,
            });
        }

        let mut hitboxes = Vec::with_capacity(num_hitboxes);
        for i in 0..num_hitboxes {
            let base = hitbox_index.saturating_add(i * 32);
            let bone = usize::try_from(read_i32(data, base)?)
                .ok()
                .filter(|&b| b < num_bones)
                .ok_or(MdlError::Truncated("hitbox bone"))?;
            let v = |at: usize| -> Result<Vec3, MdlError> {
                Ok(Vec3::new(
                    read_f32(data, base + at)?,
                    read_f32(data, base + at + 4)?,
                    read_f32(data, base + at + 8)?,
                ))
            };
            hitboxes.push(RawHitbox {
                bone,
                group: read_i32(data, base + 4)?,
                bbmin: v(8)?,
                bbmax: v(20)?,
            });
        }

        let mut sequences = Vec::with_capacity(num_seq);
        for i in 0..num_seq {
            let base = seq_index.saturating_add(i * 176);
            let label = data
                .get(base..base.saturating_add(32))
                .map(read_cstr)
                .ok_or(MdlError::Truncated("sequence label"))?;
            sequences.push(RawSequence {
                label,
                fps: read_f32(data, base + 32)?,
                flags: read_i32(data, base + 36)?,
                activity: read_i32(data, base + 40)?,
                actweight: read_i32(data, base + 44)?,
                linearmovement: [
                    read_f32(data, base + 76)?,
                    read_f32(data, base + 80)?,
                    read_f32(data, base + 84)?,
                ],
                numframes: read_i32(data, base + 56)?,
                numblends: read_i32(data, base + 120)?,
                animindex: count(base + 124)?,
                blendstart: [read_f32(data, base + 136)?, read_f32(data, base + 140)?],
                blendend: [read_f32(data, base + 144)?, read_f32(data, base + 148)?],
                seqgroup: read_i32(data, base + 156)?,
            });
        }

        // `mstudioseqgroup_t`: `label[32]`, `name[64]`, an unused pointer and the cache `data`
        // (104 bytes). Only the table that fits the file is read, and no more than the
        // engine's 16 groups; a group a sequence names beyond it is never loaded.
        let mut seq_groups = Vec::new();
        for g in 0..num_seqgroups.min(MAX_SEQ_GROUPS) {
            let base = seqgroup_index.saturating_add(g * 104);
            let (Some(label), Some(path)) = (
                data.get(base..base.saturating_add(32)),
                data.get(base.saturating_add(32)..base.saturating_add(96)),
            ) else {
                break;
            };
            seq_groups.push(RawSeqGroup {
                label: read_cstr(label),
                name: read_cstr(path),
            });
        }

        Ok(Self {
            name,
            flags,
            bones,
            controllers,
            sequences,
            hitboxes,
            seq_groups,
            data: data.to_vec(),
            group_data: vec![None; MAX_SEQ_GROUPS],
        })
    }

    /// The `IDSQ` files this model needs for its sequences of other groups, as
    /// `(group number, path)` with the path made ready for a file lookup (`\` -> `/`, no
    /// leading `/`). A group no sequence uses is left out, as the engine only loads a group
    /// when one of its sequences is posed (`R_GetAnim`).
    pub fn external_groups(&self) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = Vec::new();
        for seq in &self.sequences {
            let Ok(group) = usize::try_from(seq.seqgroup) else {
                continue;
            };
            if group == 0 || out.iter().any(|(g, _)| *g == group) {
                continue;
            }
            if let Some(entry) = self.seq_groups.get(group) {
                let path = entry.name.replace('\\', "/");
                out.push((group, path.trim_start_matches('/').to_string()));
            }
        }
        out.sort_by_key(|(g, _)| *g);
        out
    }

    /// Supplies the bytes of the `IDSQ` file of sequence group `group` (see
    /// [`external_groups`](Self::external_groups)). Refuses (never panics) bytes that are not
    /// an `IDSQ` v10 file and a group the model does not have.
    pub fn attach_group(&mut self, group: usize, bytes: &[u8]) -> Result<(), MdlError> {
        if group == 0 || group >= self.seq_groups.len() || group >= MAX_SEQ_GROUPS {
            return Err(MdlError::InvalidHeader);
        }
        if bytes.len() < 8 || &bytes[0..4] != IDSQ_MAGIC || read_i32(bytes, 4)? != MDL_VERSION {
            return Err(MdlError::InvalidHeader);
        }
        self.group_data[group] = Some(std::sync::Arc::from(bytes));
        Ok(())
    }

    /// The animation bytes of sequence group `group`; `None` for a group whose file was not
    /// supplied (the engine would read a null cache pointer there).
    pub fn pose_group(&self, group: i32) -> Option<PoseGroup<'_>> {
        let group = usize::try_from(group).ok()?;
        if group == 0 {
            return Some(PoseGroup { data: &self.data });
        }
        let data = self.group_data.get(group)?.as_deref()?;
        Some(PoseGroup { data })
    }

    /// [`PoseGroup::anim_entry`] of the model file itself (group 0).
    pub fn anim_entry(&self, anim_base: usize, bone: usize) -> Option<(usize, [u16; 6])> {
        PoseGroup { data: &self.data }.anim_entry(anim_base, bone)
    }

    /// [`PoseGroup::anim_value`] of the model file itself (group 0).
    pub fn anim_value(&self, pos: usize) -> Option<(u8, u8, i16)> {
        PoseGroup { data: &self.data }.anim_value(pos)
    }
}

/// The raw values of position channel `chan` of the `mstudioanim_t` at `anim_off`, one for each
/// of `num_frames` frames, or `None` when the channel is not animated. The flag tells which of
/// the two sums `R_StudioCalcBonePosition` (`hw.dll` `0x101f6560`) does with the value: `true`
/// where it blends with the next frame (in doubles, here with a fraction of 0), `false` where it
/// adds the scaled value alone (in floats). They can round differently.
///
/// A frame past the file or past 4096 runs reads 0.
fn studio_anim_pos_values(
    data: &[u8],
    anim_off: usize,
    chan: usize,
    num_frames: usize,
) -> Option<Vec<(i16, bool)>> {
    let rel = match read_u16(data, anim_off + chan * 2) {
        Ok(rel) if rel != 0 => usize::from(rel),
        _ => return None,
    };
    let mut out = vec![(0i16, false); num_frames];
    let mut ptr = anim_off + rel;
    let mut first = 0usize;
    for _ in 0..4096 {
        if first >= num_frames {
            break;
        }
        let (Some(&valid), Some(&total)) = (data.get(ptr), data.get(ptr + 1)) else {
            break;
        };
        let (valid, total) = (usize::from(valid), usize::from(total));
        if total == 0 {
            break;
        }
        // A run that claims more values than frames holds every later frame at its first value.
        let stuck = total < valid;
        let end = if stuck {
            num_frames
        } else {
            (first + total).min(num_frames)
        };
        for (i, slot) in out[first..end].iter_mut().enumerate() {
            let k = if stuck { 0 } else { i };
            let (at, blends) = if valid > k {
                (ptr + 2 + k * 2, valid > k + 1)
            } else {
                (ptr + valid * 2, total <= k + 1)
            };
            *slot = (read_i16(data, at).unwrap_or(0), blends);
        }
        first = end;
        ptr += (valid + 1) * 2;
    }
    Some(out)
}

fn bound_vertex(
    mins: &mut [f32; 3],
    maxs: &mut [f32; 3],
    count: &mut usize,
    v: [f32; 3],
) -> Option<()> {
    for &c in &v {
        if !c.is_finite() {
            return None;
        }
    }
    if *count == 0 {
        *mins = v;
        *maxs = v;
    } else {
        // Plain comparisons, as the original: `min`/`max` may swap `0.0` and `-0.0`.
        for a in 0..3 {
            if mins[a] > v[a] {
                mins[a] = v[a];
            }
            if v[a] > maxs[a] {
                maxs[a] = v[a];
            }
        }
    }
    *count += 1;
    Some(())
}

/// The box of a studio model as `Mod_GetStudioBounds` of `hw.dll` 10210 computes it
/// (`0x101f5cd0` -> `0x101f7220`): the client's answer to a consistency check, which a server
/// compares without tolerance.
///
/// It bounds every submodel vertex (untransformed), and for each sequence plus and minus half
/// the extent of the bone positions over its frames. Two quirks of the original matter, because
/// the boxes in `mp.dll` were made with them: the animation of bone 0 is used for every bone
/// (the `mstudioanim_t` pointer never advances), and sequences of external groups are not left
/// out (their `animindex` is read in this file).
pub fn studio_bounds(data: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    if data.len() < 244 || &data[0..4] != MDL_MAGIC || read_i32(data, 4).ok()? != MDL_VERSION {
        return None;
    }
    let num_bones = usize::try_from(read_i32(data, 140).ok()?).ok()?;
    let bone_index = usize::try_from(read_i32(data, 144).ok()?).ok()?;
    let num_seq = usize::try_from(read_i32(data, 164).ok()?).ok()?;
    let seq_index = usize::try_from(read_i32(data, 168).ok()?).ok()?;
    let num_bodyparts = usize::try_from(read_i32(data, 204).ok()?).ok()?;
    let bodypart_index = usize::try_from(read_i32(data, 208).ok()?).ok()?;

    // The per-sequence loop below walks bones x sequences x frames; keep it to model sizes.
    if num_bones > MAX_PARSED_BONES || num_seq > MAX_PARSED_SEQUENCES {
        return None;
    }
    if bone_index.checked_add(num_bones.checked_mul(112)?)? > data.len() {
        return None;
    }
    if seq_index.checked_add(num_seq.checked_mul(176)?)? > data.len() {
        return None;
    }
    if bodypart_index.checked_add(num_bodyparts.checked_mul(76)?)? > data.len() {
        return None;
    }

    let mut mins = [0.0f32; 3];
    let mut maxs = [0.0f32; 3];
    let mut vert_count = 0usize;
    // Bodyparts may share one submodel table and submodels one vertex table: charge what is
    // walked, and the per-frame work below, so a small file cannot make this run for minutes.
    let mut budget = DecodeBudget::default();
    let mut work = 0usize;

    // The original reads the submodels as one table right behind the bodyparts. `modelindex` is
    // the same place in every model the retail tools wrote, and right in the others as well.
    let mut submodels = Vec::new();
    for i in 0..num_bodyparts {
        let bp = bodypart_index + i * 76;
        let count = usize::try_from(read_i32(data, bp + 64).ok()?).ok()?;
        let index = usize::try_from(read_i32(data, bp + 72).ok()?).ok()?;
        if index.checked_add(count.checked_mul(112)?)? > data.len() {
            return None;
        }
        for j in 0..count {
            if !budget.take_submodel() {
                return None;
            }
            submodels.push(index + j * 112);
        }
    }
    for m in submodels {
        let num_verts = usize::try_from(read_i32(data, m + 80).ok()?).ok()?;
        let vert_index = usize::try_from(read_i32(data, m + 88).ok()?).ok()?;
        if vert_index.checked_add(num_verts.checked_mul(12)?)? > data.len() {
            return None;
        }
        if !budget.take_geometry(num_verts) {
            return None;
        }
        for k in 0..num_verts {
            let vo = vert_index + k * 12;
            let v = [
                read_f32(data, vo).ok()?,
                read_f32(data, vo + 4).ok()?,
                read_f32(data, vo + 8).ok()?,
            ];
            bound_vertex(&mut mins, &mut maxs, &mut vert_count, v)?;
        }
    }

    for i in 0..num_seq {
        let s = seq_index + i * 176;
        let num_frames = usize::try_from(read_i32(data, s + 56).ok()?)
            .ok()?
            .min(4096);
        let anim_index = usize::try_from(read_i32(data, s + 124).ok()?).ok()?;
        if anim_index.checked_add(12)? > data.len() {
            continue;
        }
        work = work.checked_add(num_frames.checked_mul(num_bones.max(1))?)?;
        if work > MAX_BOUNDS_WORK {
            return None;
        }
        let channels: [_; 3] =
            std::array::from_fn(|c| studio_anim_pos_values(data, anim_index, c, num_frames));
        let mut bone_mins = [0.0f32; 3];
        let mut bone_maxs = [0.0f32; 3];
        let mut bone_count = 0usize;
        for j in 0..num_bones {
            let bo = bone_index + j * 112;
            let mut val = [0.0f32; 3];
            let mut scl = [0.0f32; 3];
            for c in 0..3 {
                val[c] = read_f32(data, bo + 64 + c * 4).ok()?;
                scl[c] = read_f32(data, bo + 88 + c * 4).ok()?;
            }
            for frame in 0..num_frames {
                let mut pos = val;
                for c in 0..3 {
                    if let Some(values) = &channels[c] {
                        let (v, blends) = values[frame];
                        pos[c] = if blends {
                            (f64::from(v) * f64::from(scl[c]) + f64::from(val[c])) as f32
                        } else {
                            val[c] + f32::from(v) * scl[c]
                        };
                    }
                }
                bound_vertex(&mut bone_mins, &mut bone_maxs, &mut bone_count, pos)?;
            }
        }
        if bone_count > 0 {
            let size: [f32; 3] = std::array::from_fn(|c| bone_maxs[c] - bone_mins[c]);
            for half in [0.5f32, -0.5] {
                let pt = size.map(|v| half * v);
                bound_vertex(&mut mins, &mut maxs, &mut vert_count, pt)?;
            }
        }
    }

    Some((mins, maxs))
}

/// Reads per-sequence `motiontype`, `motionbone`, `linearmovement`, `bbmin`, and `bbmax`
/// (`mstudioseqdesc_t` offsets `+68..+120`) directly from raw MDL v10 bytes.
pub fn studio_sequence_motion_metas(data: &[u8]) -> Vec<SeqMotionMeta> {
    if data.len() < 244 || &data[0..4] != MDL_MAGIC || read_i32(data, 4).ok() != Some(MDL_VERSION) {
        return Vec::new();
    }
    let Ok(num_seq) = read_i32(data, 164)
        .and_then(|n| usize::try_from(n).map_err(|_| MdlError::Truncated("seq")))
    else {
        return Vec::new();
    };
    let Ok(seq_index) = read_i32(data, 168)
        .and_then(|n| usize::try_from(n).map_err(|_| MdlError::Truncated("seq")))
    else {
        return Vec::new();
    };
    if seq_index
        .checked_add(num_seq.saturating_mul(176))
        .is_none_or(|end| end > data.len())
    {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(num_seq);
    for i in 0..num_seq {
        let base = seq_index + i * 176;
        out.push(SeqMotionMeta {
            motiontype: read_i32(data, base + 68).unwrap_or(0),
            motionbone: read_i32(data, base + 72).unwrap_or(0),
            linearmovement: Vec3::new(
                read_f32(data, base + 76).unwrap_or(0.0),
                read_f32(data, base + 80).unwrap_or(0.0),
                read_f32(data, base + 84).unwrap_or(0.0),
            ),
            bbmin: Vec3::new(
                read_f32(data, base + 96).unwrap_or(0.0),
                read_f32(data, base + 100).unwrap_or(0.0),
                read_f32(data, base + 104).unwrap_or(0.0),
            ),
            bbmax: Vec3::new(
                read_f32(data, base + 108).unwrap_or(0.0),
                read_f32(data, base + 112).unwrap_or(0.0),
                read_f32(data, base + 116).unwrap_or(0.0),
            ),
        });
    }
    out
}

/// Reads per-sequence `linearmovement` vectors (`mstudioseqdesc_t` offsets `+76..+88`) directly
/// from raw MDL v10 bytes without altering `MdlSequence`'s struct layout.
pub fn studio_sequence_linear_movements(data: &[u8]) -> Vec<Vec3> {
    if data.len() < 244 || &data[0..4] != MDL_MAGIC || read_i32(data, 4).ok() != Some(MDL_VERSION) {
        return Vec::new();
    }
    let Ok(num_seq) = read_i32(data, 164)
        .and_then(|n| usize::try_from(n).map_err(|_| MdlError::Truncated("seq")))
    else {
        return Vec::new();
    };
    let Ok(seq_index) = read_i32(data, 168)
        .and_then(|n| usize::try_from(n).map_err(|_| MdlError::Truncated("seq")))
    else {
        return Vec::new();
    };
    if seq_index
        .checked_add(num_seq.saturating_mul(176))
        .is_none_or(|end| end > data.len())
    {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(num_seq);
    for i in 0..num_seq {
        let base = seq_index + i * 176;
        let v = Vec3::new(
            read_f32(data, base + 76).unwrap_or(0.0),
            read_f32(data, base + 80).unwrap_or(0.0),
            read_f32(data, base + 84).unwrap_or(0.0),
        );
        out.push(v);
    }
    out
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, MdlError> {
    let arr: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(MdlError::Truncated("u16"))?
        .try_into()
        .map_err(|_| MdlError::Truncated("u16"))?;
    Ok(u16::from_le_bytes(arr))
}

fn read_i16(bytes: &[u8], offset: usize) -> Result<i16, MdlError> {
    let arr: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(MdlError::Truncated("i16"))?
        .try_into()
        .map_err(|_| MdlError::Truncated("i16"))?;
    Ok(i16::from_le_bytes(arr))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32, MdlError> {
    let arr: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(MdlError::Truncated("i32"))?
        .try_into()
        .map_err(|_| MdlError::Truncated("i32"))?;
    Ok(i32::from_le_bytes(arr))
}

fn read_f32(bytes: &[u8], offset: usize) -> Result<f32, MdlError> {
    let arr: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(MdlError::Truncated("f32"))?
        .try_into()
        .map_err(|_| MdlError::Truncated("f32"))?;
    Ok(f32::from_le_bytes(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original walk: one frame at a time from the start of the channel.
    fn per_frame_reference(data: &[u8], start: usize, frame: usize, max_runs: usize) -> f32 {
        let (mut ptr, mut k, mut guard) = (start, frame, 0usize);
        while ptr + 2 <= data.len() && guard < max_runs {
            guard += 1;
            let valid = data[ptr] as usize;
            let total = data[ptr + 1] as usize;
            if total == 0 {
                return 0.0;
            }
            if k < total {
                let idx = if valid == 0 { 0 } else { k.min(valid - 1) };
                return read_i16(data, ptr + 2 + idx * 2).map_or(0.0, f32::from);
            }
            k -= total;
            ptr += (valid + 1) * 2;
        }
        0.0
    }

    #[test]
    fn gap_293_channel_values_match_the_per_frame_walk() {
        // Deterministic noise with small `valid`/`total` bytes so runs of every shape occur,
        // including zero totals, runs past the end and valid > total.
        let mut seed = 0x2545_f491u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for round in 0..300 {
            let len = 8 + (next() % 120) as usize;
            let data: Vec<u8> = (0..len)
                .map(|i| {
                    let r = next();
                    if i % 2 == 0 || round % 3 == 0 {
                        (r % 7) as u8
                    } else {
                        r as u8
                    }
                })
                .collect();
            let start = (next() % 6) as usize;
            let frames = 1 + (next() % 40) as usize;
            for max_runs in [2048, 3] {
                let fast = anim_channel_values(&data, start, frames, max_runs);
                for (f, &got) in fast.iter().enumerate() {
                    let want = per_frame_reference(&data, start, f, max_runs);
                    assert_eq!(got, want, "round {round} frame {f} max_runs {max_runs}");
                }
            }
        }
    }

    #[test]
    fn gap_293_a_long_hostile_channel_is_decoded_in_one_pass() {
        // 3000 one-frame runs, asked for 200 000 frames: the per-frame walk would take
        // ~6e8 steps; one pass is linear in the frames.
        let mut data = Vec::new();
        for _ in 0..3000 {
            data.extend_from_slice(&[1, 1, 7, 0]);
        }
        let started = std::time::Instant::now();
        let values = anim_channel_values(&data, 0, 200_000, 2048);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(values[0], 7.0);
        assert_eq!(values[2047], 7.0);
        assert_eq!(values[2048], 0.0, "past the 2048-run limit");
    }

    #[test]
    fn studio_bounds_computes_mesh_vertex_bounds_and_rejects_bad_data() {
        assert!(studio_bounds(&[0u8; 64]).is_none());

        let bp_off = 244usize;
        let mod_off = bp_off + 76;
        let vert_off = mod_off + 112;
        let mut buf = vec![0u8; vert_off + 24];
        buf[0..4].copy_from_slice(MDL_MAGIC);
        buf[4..8].copy_from_slice(&MDL_VERSION.to_le_bytes());
        buf[204..208].copy_from_slice(&1i32.to_le_bytes());
        buf[208..212].copy_from_slice(&(bp_off as i32).to_le_bytes());
        buf[bp_off + 64..bp_off + 68].copy_from_slice(&1i32.to_le_bytes());
        buf[bp_off + 72..bp_off + 76].copy_from_slice(&(mod_off as i32).to_le_bytes());
        buf[mod_off + 80..mod_off + 84].copy_from_slice(&2i32.to_le_bytes());
        buf[mod_off + 88..mod_off + 92].copy_from_slice(&(vert_off as i32).to_le_bytes());

        let write_vec = |dst: &mut [u8], off: usize, v: [f32; 3]| {
            for (i, f) in v.iter().enumerate() {
                dst[off + i * 4..off + i * 4 + 4].copy_from_slice(&f.to_le_bytes());
            }
        };
        write_vec(&mut buf, vert_off, [-10.0, -5.0, 0.0]);
        write_vec(&mut buf, vert_off + 12, [8.0, 25.0, 12.0]);
        assert_eq!(
            studio_bounds(&buf),
            Some(([-10.0, -5.0, 0.0], [8.0, 25.0, 12.0]))
        );

        write_vec(&mut buf, vert_off + 12, [f32::NAN, 0.0, 0.0]);
        assert!(studio_bounds(&buf).is_none());
    }

    #[test]
    fn gap_245_external_seqgroup_and_skin_families_load() {
        let mut mdl = vec![0u8; 244];
        mdl[0..4].copy_from_slice(MDL_MAGIC);
        mdl[4..8].copy_from_slice(&MDL_VERSION.to_le_bytes());

        let bone_off = mdl.len();
        mdl.resize(bone_off + 112, 0);
        mdl[bone_off..bone_off + 4].copy_from_slice(b"root");
        mdl[bone_off + 32..bone_off + 36].copy_from_slice(&(-1i32).to_le_bytes());
        for ch in 0..6 {
            mdl[bone_off + 40 + ch * 4..bone_off + 44 + ch * 4]
                .copy_from_slice(&(-1i32).to_le_bytes());
            mdl[bone_off + 88 + ch * 4..bone_off + 92 + ch * 4]
                .copy_from_slice(&1.0f32.to_le_bytes());
        }
        mdl[140..144].copy_from_slice(&1i32.to_le_bytes());
        mdl[144..148].copy_from_slice(&(bone_off as i32).to_le_bytes());

        // 2 skin families x 1 skinref
        let skin_off = mdl.len();
        mdl.extend_from_slice(&0u16.to_le_bytes());
        mdl.extend_from_slice(&1u16.to_le_bytes());
        mdl[192..196].copy_from_slice(&1i32.to_le_bytes());
        mdl[196..200].copy_from_slice(&2i32.to_le_bytes());
        mdl[200..204].copy_from_slice(&(skin_off as i32).to_le_bytes());

        // 2 seqgroups (0 + external "models/test01.mdl")
        let sg_off = mdl.len();
        mdl.resize(sg_off + 2 * 104, 0);
        mdl[sg_off + 104 + 32..sg_off + 104 + 32 + 18].copy_from_slice(b"models/test01.mdl\0");
        mdl[172..176].copy_from_slice(&2i32.to_le_bytes());
        mdl[176..180].copy_from_slice(&(sg_off as i32).to_le_bytes());

        // 1 seq pointing to seqgroup 1, anim_index 64, 1 frame, 1 blend
        let seq_off = mdl.len();
        mdl.resize(seq_off + 176, 0);
        mdl[seq_off..seq_off + 4].copy_from_slice(b"ext0");
        mdl[seq_off + 32..seq_off + 36].copy_from_slice(&30.0f32.to_le_bytes());
        mdl[seq_off + 56..seq_off + 60].copy_from_slice(&1i32.to_le_bytes());
        mdl[seq_off + 120..seq_off + 124].copy_from_slice(&1i32.to_le_bytes());
        mdl[seq_off + 124..seq_off + 128].copy_from_slice(&64i32.to_le_bytes());
        mdl[seq_off + 156..seq_off + 160].copy_from_slice(&1i32.to_le_bytes());
        mdl[164..168].copy_from_slice(&1i32.to_le_bytes());
        mdl[168..172].copy_from_slice(&(seq_off as i32).to_le_bytes());

        // External IDSQ file at offset 64: mstudioanim_t (12B) + 1 RLE value for channel 0 (dx = 42)
        let mut idsq = vec![0u8; 64 + 12 + 4];
        idsq[0..4].copy_from_slice(IDSQ_MAGIC);
        idsq[4..8].copy_from_slice(&MDL_VERSION.to_le_bytes());
        idsq[64..66].copy_from_slice(&12u16.to_le_bytes()); // channel 0 rel offset
        idsq[76] = 1; // valid = 1
        idsq[77] = 1; // total = 1
        idsq[78..80].copy_from_slice(&42i16.to_le_bytes());

        let vfs = Vfs::from_layered_memory(
            [
                ("models/test.mdl".to_string(), mdl),
                ("models/test01.mdl".to_string(), idsq),
            ],
            cs_vfs::VfsConfig::default(),
        );
        let loaded = StudioModel::load(&vfs, "models/test.mdl").expect("load with IDSQ");
        assert_eq!(loaded.resolve_skin_texture(0, 0), 0);
        assert_eq!(loaded.resolve_skin_texture(1, 0), 1);
        // GoldSrc: skin >= numskinfamilies falls back to family 0 (not the last family).
        assert_eq!(loaded.resolve_skin_texture(2, 0), 0);
        assert_eq!(loaded.resolve_skin_texture(3, 0), 0);
        assert!(!loaded.sequences[0].bone_anims.is_empty());
        let bones = loaded.evaluate_bones_full(&BoneEvalParams {
            sequence: 0,
            ..BoneEvalParams::default()
        });
        assert!((bones[0].transform_point3(Vec3::ZERO).x - 42.0).abs() < 1e-4);
    }

    #[test]
    fn gap_245_mdl_extension_strip_is_case_insensitive() {
        assert_eq!(strip_mdl_extension("models/FOO.MDL"), Some("models/FOO"));
        assert_eq!(strip_mdl_extension("models/foo.Mdl"), Some("models/foo"));
        assert_eq!(strip_mdl_extension("models/foo.mdl"), Some("models/foo"));
        assert_eq!(strip_mdl_extension("models/foo.bsp"), None);
        assert_eq!(strip_mdl_extension("mdl"), None);
    }

    #[test]
    fn a_vertex_keeps_the_normal_it_is_first_drawn_with() {
        // Two strips of a submodel: the second draws vertex 1 with another normal.
        let strip = |corners: [(i16, i16); 3]| {
            let mut data = 3i16.to_le_bytes().to_vec();
            for (vert, norm) in corners {
                for value in [vert, norm, 0, 0] {
                    data.extend(value.to_le_bytes());
                }
            }
            data.extend([0, 0]);
            data
        };
        let verts = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        let norms = [Vec3::X, Vec3::Y, Vec3::Z];
        let mut first = vec![None; verts.len()];
        let mut decode = |corners| {
            decode_mesh_tristrips(
                &strip(corners),
                0,
                &verts,
                &[0; 4],
                &norms,
                &[5, 6, 7],
                &mut first,
                1.0,
                1.0,
                &mut DecodeBudget::default(),
            )
            .unwrap()
        };
        let one = decode([(0, 0), (1, 1), (2, 0)]);
        assert!(one.iter().all(|v| v.first_normal == v.normal));
        let two = decode([(1, 2), (3, 2), (2, 1)]);
        let seen = |pos: Vec3| two.iter().find(|v| v.pos == pos).unwrap();
        let moved = seen(Vec3::X);
        assert_eq!((moved.normal, moved.norm_bone), (Vec3::Z, 7));
        assert_eq!((moved.first_normal, moved.first_norm_bone), (Vec3::Y, 6));
        assert_eq!(seen(Vec3::Z).first_normal, Vec3::Z);
        assert_eq!(seen(Vec3::Y).first_normal, Vec3::X);
    }

    #[test]
    fn gap_245_remap_uses_mesh_skinref_not_texture_index() {
        let vert = MdlVertexRef {
            pos: Vec3::ZERO,
            normal: Vec3::Z,
            bone: 0,
            norm_bone: 0,
            uv: [1.0, 1.0],
            first_normal: Vec3::Z,
            first_norm_bone: 0,
        };
        // Parse left texture_index == skinref (no textures yet); family 0 maps skinref 1 -> tex 2.
        // A stale texture_index of 0 must not be used for the lookup.
        let mut parts = vec![MdlBodyPart {
            name: "b".into(),
            submodels: vec![MdlSubModel {
                name: "s".into(),
                normal_zero: Vec3::Z,
                normal_zero_bone: 0,
                meshes: vec![MdlMesh {
                    texture_index: 0,
                    skinref: 1,
                    vertices: vec![vert],
                }],
            }],
        }];
        let tex = |w: u32| MdlTexture {
            name: "t".into(),
            width: w,
            height: 32,
            flags: 0,
            rgba: vec![0; (w * 32 * 4) as usize],
        };
        let textures = vec![tex(64), tex(64), tex(128)];
        remap_mesh_textures(&mut parts, &[0, 2], &textures);
        let mesh = &parts[0].submodels[0].meshes[0];
        assert_eq!(mesh.texture_index, 2);
        assert!((mesh.vertices[0].uv[0] - 0.5).abs() < 1e-6);
        assert!((mesh.vertices[0].uv[1] - 2.0).abs() < 1e-6);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn steam_cstrike_vfs() -> Option<Vfs> {
        let root = std::path::Path::new(r"D:\SteamLibrary\steamapps\common\Half-Life");
        if !root.join("cstrike").is_dir() {
            return None;
        }
        Vfs::discover(Some(root), cs_vfs::VfsConfig::default()).ok()
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_v_m4a1_usp_ak47_sequences_and_5004_events() {
        let Some(vfs) = steam_cstrike_vfs() else {
            return;
        };

        let m4 = StudioModel::load(&vfs, "models/v_m4a1.mdl").expect("load v_m4a1.mdl");
        assert_eq!(m4.sequences[0].label, "idle");
        assert_eq!(m4.sequences[4].label, "reload");
        assert_eq!(m4.sequences[5].label, "draw");
        assert_eq!(m4.sequences[6].label, "add_silencer");
        assert_eq!(m4.sequences[7].label, "idle_unsil");
        assert_eq!(m4.sequences[11].label, "reload_unsil");
        assert_eq!(m4.sequences[12].label, "draw_unsil");
        assert_eq!(m4.sequences[13].label, "detach_silencer");
        assert!(
            m4.sequences[6]
                .events
                .iter()
                .any(|e| e.event == 5004 && e.options.contains("silencer_on")),
            "v_m4a1 add_silencer missing 5004 sound event: {:?}",
            m4.sequences[6].events
        );
        assert!(
            m4.sequences[13]
                .events
                .iter()
                .any(|e| e.event == 5004 && e.options.contains("silencer_off")),
            "v_m4a1 detach_silencer missing 5004 sound event: {:?}",
            m4.sequences[13].events
        );

        let usp = StudioModel::load(&vfs, "models/v_usp.mdl").expect("load v_usp.mdl");
        assert_eq!(usp.sequences[0].label, "idle");
        assert_eq!(usp.sequences[5].label, "reload");
        assert_eq!(usp.sequences[6].label, "draw");
        assert_eq!(usp.sequences[7].label, "add_silencer");
        assert_eq!(usp.sequences[8].label, "idle_unsil");
        assert_eq!(usp.sequences[13].label, "reload_unsil");
        assert_eq!(usp.sequences[14].label, "draw_unsil");
        assert_eq!(usp.sequences[15].label, "detach_silencer");

        let ak = StudioModel::load(&vfs, "models/v_ak47.mdl").expect("load v_ak47.mdl");
        let reload_ev: Vec<&str> = ak.sequences[1]
            .events
            .iter()
            .filter(|e| e.event == 5004)
            .map(|e| e.options.as_str())
            .collect();
        assert!(
            reload_ev.iter().any(|s| s.contains("ak47_clipout")),
            "{reload_ev:?}"
        );
        assert!(
            reload_ev.iter().any(|s| s.contains("ak47_clipin")),
            "{reload_ev:?}"
        );
        assert!(
            ak.sequences[2]
                .events
                .iter()
                .any(|e| e.event == 5004 && e.options.contains("ak47_boltpull")),
            "v_ak47 draw missing boltpull 5004: {:?}",
            ak.sequences[2].events
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_urban_9way_aim_blend_linearmovement_and_p_ak47_bonemerge() {
        let Some(vfs) = steam_cstrike_vfs() else {
            return;
        };
        let urban_bytes = vfs
            .read_bytes("models/player/urban/urban.mdl")
            .expect("urban.mdl bytes");
        let linear = studio_sequence_linear_movements(&urban_bytes);
        let urban = StudioModel::load(&vfs, "models/player/urban/urban.mdl").expect("urban.mdl");
        let p_ak = StudioModel::load(&vfs, "models/p_ak47.mdl").expect("p_ak47.mdl");

        assert!((linear[3].x - 64.0).abs() < 2.0);
        assert!((linear[4].x - 150.0).abs() < 2.0);
        assert!((linear[5].x - 75.0).abs() < 2.0);

        let aim_seq = urban
            .sequences
            .iter()
            .position(|s| s.label == "ref_aim_ak47")
            .expect("ref_aim_ak47 sequence");
        assert_eq!(urban.sequences[aim_seq].blends.len(), 9);
        let rhand = urban
            .bones
            .iter()
            .position(|b| b.name == "Bip01 R Hand")
            .expect("Bip01 R Hand");

        let pos_at = |blending: [u8; 2]| {
            let bones = urban.evaluate_bones_full(&BoneEvalParams {
                sequence: aim_seq,
                blending,
                ..BoneEvalParams::default()
            });
            bones[rhand].transform_point3(Vec3::ZERO)
        };
        let up = pos_at([127, 0]);
        let level = pos_at([127, 127]);
        let down = pos_at([127, 255]);
        assert!(
            up.z > level.z + 3.0 && level.z > down.z + 2.0,
            "9-way pitch blend must lift R Hand Z monotonically (up={up:?}, level={level:?}, down={down:?})"
        );
        let left = pos_at([0, 127]);
        let right = pos_at([255, 127]);
        assert!(
            (left.y - right.y).abs() > 4.0,
            "9-way yaw blend must swivel R Hand Y (left={left:?}, right={right:?})"
        );

        let parent_bones = urban.evaluate_bones_full(&BoneEvalParams {
            sequence: aim_seq,
            blending: [127, 64],
            gait: Some((4, 12.0)),
            ..BoneEvalParams::default()
        });
        let merged = p_ak.evaluate_bones_merged(&urban, &parent_bones);
        let p_rhand = p_ak
            .bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("Bip01 R Hand"))
            .expect("p_ak47 Bip01 R Hand");
        assert!((merged[p_rhand] - parent_bones[rhand]).abs_diff_eq(Mat4::ZERO, 1e-5));
    }

    /// The bones of a held weapon without a counterpart in the player move by the sequence of the
    /// weapon. In the stock weapons they never leave their default pose, so there every matrix is
    /// what the default pose gives.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn no_bone_of_a_stock_weapon_moves_in_the_hand() {
        let Some(vfs) = steam_cstrike_vfs() else {
            return;
        };
        let urban = StudioModel::load(&vfs, "models/player/urban/urban.mdl").expect("urban.mdl");
        let hand = urban.evaluate_bones_full(&BoneEvalParams {
            sequence: 20,
            blending: [100, 50],
            gait: Some((4, 7.5)),
            ..BoneEvalParams::default()
        });
        let weapons: Vec<String> = vfs
            .list_dir("models", Some("mdl"))
            .into_iter()
            .filter(|name| name.starts_with("p_"))
            .collect();
        assert!(weapons.len() >= 40, "only {} weapons", weapons.len());
        let (mut own_bones, mut worst) = (0, 0.0f32);
        for name in &weapons {
            let weapon = StudioModel::load(&vfs, &format!("models/{name}")).expect(name);
            let mut still = vec![Mat4::IDENTITY; weapon.bones.len()];
            for (i, bone) in weapon.bones.iter().enumerate() {
                let same = urban
                    .bones
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(&bone.name));
                still[i] = if let Some(same) = same {
                    hand[same]
                } else {
                    own_bones += 1;
                    let local = Mat4::from_rotation_translation(
                        goldsrc_angle_quat(bone.default_rot),
                        bone.default_pos,
                    );
                    usize::try_from(bone.parent).map_or(local, |parent| still[parent] * local)
                };
            }
            for (sequence, seq) in weapon.sequences.iter().enumerate() {
                for frame in 0..seq.num_frames {
                    for controller in [0, 127, 255] {
                        let mut moved = vec![Mat4::IDENTITY; weapon.bones.len()];
                        weapon.merge_bones_into(
                            &urban,
                            &hand,
                            &BoneEvalParams {
                                sequence,
                                frame: frame as f32,
                                controller: [controller; 4],
                                ..BoneEvalParams::default()
                            },
                            &mut |root| root,
                            &mut PoseScratch::default(),
                            &mut moved,
                        );
                        for (moved, still) in moved.iter().zip(&still) {
                            worst = moved
                                .to_cols_array()
                                .iter()
                                .zip(still.to_cols_array())
                                .fold(worst, |worst, (a, b)| worst.max((a - b).abs()));
                        }
                    }
                }
            }
        }
        assert!(own_bones > 0, "nothing was tested");
        println!(
            "{} weapons, {own_bones} bones of their own, off by {worst} at most",
            weapons.len()
        );
        // Rounding of the blend between two equal frames.
        assert!(worst < 1e-5, "a bone is off by {worst}");
    }

    #[test]
    fn a_held_weapon_moves_the_bones_the_player_does_not_have() {
        let player = stepped_model(&[("Bip01", -1), ("Bip01 R Hand", 0)], 1, 1, 1);
        let weapon = stepped_model(
            &[("bip01 r hand", -1), ("charm", 0), ("loose", -1)],
            2,
            2,
            9,
        );
        let hand = [
            Mat4::from_translation(Vec3::Y),
            Mat4::from_translation(Vec3::new(5.0, 6.0, 7.0)),
        ];
        let merge = |sequence, frame, stretch| {
            let mut world = [Mat4::IDENTITY; 3];
            let params = BoneEvalParams {
                sequence,
                frame,
                // Of the player: a weapon has only its first blend.
                blending: [255, 255],
                ..BoneEvalParams::default()
            };
            let scratch = &mut PoseScratch::default();
            let mut fx = |root| root * Mat4::from_scale(stretch);
            let n = weapon.merge_bones_into(&player, &hand, &params, &mut fx, scratch, &mut world);
            assert_eq!(n, 3);
            world
        };
        let [held, charm, loose] = merge(1, 4.0, Vec3::ONE);
        assert_eq!(held, hand[1]);
        assert_eq!(charm.w_axis.truncate(), Vec3::new(15.5, 6.0, 7.0));
        assert_eq!(loose.w_axis.truncate(), Vec3::new(10.5, 0.0, 0.0));
        // The bone from the player has the stretch already.
        let [held, _, loose] = merge(0, 0.0, Vec3::new(1.0, 2.0, 1.0));
        assert_eq!(held, hand[1]);
        assert_eq!(loose.y_axis.truncate(), Vec3::new(0.0, 2.0, 0.0));
    }

    /// `StudioFxTransform` gets the finished matrix of a root bone: its columns grow, its place
    /// stays, and the bones on it move along.
    #[test]
    fn a_stretched_root_takes_its_bones_along() {
        let mut mdl = stepped_model(&[("root", -1), ("tip", 0)], 1, 1, 1);
        for (bone, x) in mdl.bones.iter_mut().zip([3.0, 0.0]) {
            bone.default_pos = Vec3::new(x, 4.0, 0.0);
        }
        let mut world = [Mat4::IDENTITY; 2];
        mdl.evaluate_bones_into(
            &BoneEvalParams::default(),
            None,
            &mut |root| root * Mat4::from_scale(Vec3::new(1.0, 2.0, 1.0)),
            &mut PoseScratch::default(),
            &mut world,
        );
        assert_eq!(world[0].w_axis.truncate(), Vec3::new(3.0, 4.0, 0.0));
        assert_eq!(world[0].y_axis.truncate(), Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(world[1].w_axis.truncate(), Vec3::new(3.0, 12.0, 0.0));
    }

    #[test]
    fn demo_pack_player_mdl_includes_crouch_shoot_and_crouch_reload_sequences() {
        let bytes = crate::demo_pack::mdl_builder::build_player_mdl(
            "urban.mdl",
            crate::demo_pack::mdl_builder::CT_PALETTE,
        );
        let mdl = StudioModel::parse(&bytes).expect("parse procedural player mdl");
        let labels: Vec<&str> = mdl.sequences.iter().map(|s| s.label.as_str()).collect();
        for expected in [
            "crouchrun",
            "crouch_aim_ak47",
            "crouch_shoot_ak47",
            "crouch_reload_ak47",
            "crouch_shoot_carbine",
            "crouch_reload_carbine",
            "crouch_shoot_rifle",
            "crouch_reload_rifle",
            "crouch_shoot_onehanded",
            "crouch_reload_onehanded",
            "ref_reload_ak47",
        ] {
            assert!(
                labels.contains(&expected),
                "missing procedural player sequence {expected:?}"
            );
        }
        let (bbmin, bbmax) = studio_bounds(&bytes).expect("studio_bounds on procedural player");
        assert!(bbmax[2] > bbmin[2] + 20.0);
    }

    /// A model whose bone `b` is at `10 * sequence + blend + frame / 8` on X in every sequence,
    /// from its parent; `blends` and `frames` are the same for all sequences.
    fn stepped_model(
        bones: &[(&str, i32)],
        sequences: usize,
        blends: usize,
        frames: usize,
    ) -> StudioModel {
        let bones: Vec<_> = bones
            .iter()
            .map(|&(name, parent)| MdlBone {
                name: name.into(),
                parent,
                bonecontroller: [-1; 6],
                default_pos: Vec3::ZERO,
                default_rot: Vec3::ZERO,
                pos_scale: Vec3::ONE,
                rot_scale: Vec3::ONE,
            })
            .collect();
        let sequence = |index: usize| {
            let blend = |blend: usize| {
                let x = |frame: usize| 10.0 * index as f32 + blend as f32 + frame as f32 / 8.0;
                let frames = (0..frames)
                    .map(|frame| [x(frame), 0.0, 0.0, 0.0, 0.0, 0.0])
                    .collect();
                vec![MdlBoneAnim { frames }; bones.len()]
            };
            MdlSequence {
                label: format!("seq{index}"),
                fps: 30.0,
                flags: 0,
                num_frames: frames,
                num_blends: blends,
                blend_type: [0, 0],
                blend_start: [0.0, 0.0],
                blend_end: [0.0, 0.0],
                seqgroup: 0,
                anim_index: index,
                events: Vec::new(),
                bone_anims: blend(0),
                blends: (0..blends).map(blend).collect(),
            }
        };
        StudioModel {
            name: "stepped.mdl".into(),
            sequences: (0..sequences).map(sequence).collect(),
            bones,
            controllers: Vec::new(),
            attachments: Vec::new(),
            hitboxes: Vec::new(),
            seq_groups: Vec::new(),
            textures: Vec::new(),
            skin_families: Vec::new(),
            bodyparts: Vec::new(),
        }
    }

    /// X of every bone from its parent.
    fn local_x(mdl: &StudioModel, params: &BoneEvalParams, prev: Option<[u8; 2]>) -> Vec<f32> {
        let world = mdl.evaluate_bones_full_ex(params, prev);
        let parent_x = |bone: &MdlBone| match usize::try_from(bone.parent) {
            Ok(parent) => world[parent].w_axis.x,
            Err(_) => 0.0,
        };
        let bones = mdl.bones.iter().zip(&world);
        bones.map(|(b, m)| m.w_axis.x - parent_x(b)).collect()
    }

    /// `client.dll` `0x1004c8ef..0x1004cb0c`.
    #[test]
    fn a_player_takes_every_bone_but_the_ones_from_the_spine_to_the_legs_from_the_gait() {
        let mdl = stepped_model(
            &[
                ("Bip01", -1),
                ("Bip01 Pelvis", 0),
                ("Bip01 Spine", 1),
                ("Bip01 Head", 2),
                ("Bip01 L Thigh", 1),
                ("Bip01 L Calf", 4),
                ("Bomb", 2),
            ],
            102,
            1,
            1,
        );
        let pose = |sequence: usize| {
            let params = BoneEvalParams {
                sequence,
                gait: Some((4, 0.0)),
                ..BoneEvalParams::default()
            };
            local_x(&mdl, &params, None)
        };
        let split = |body: f32| vec![40.0, 40.0, body, body, 40.0, 40.0, 40.0];
        assert_eq!(pose(2), split(20.0));
        assert_eq!(pose(7), split(70.0));
        assert_eq!(pose(100), split(1000.0));
        for whole in [8, 9, 101] {
            assert_eq!(pose(whole), vec![10.0 * whole as f32; 7], "{whole}");
        }
    }

    /// `client.dll` `0x1004bf00` for nine blends, `0x10068ab0` for the others.
    #[test]
    fn blends_lie_on_the_grid_of_the_sequence() {
        assert_eq!(nine_blend_axis(0), (0, 0.0));
        assert_eq!(nine_blend_axis(127), (0, 254.0 / 255.0));
        assert_eq!(nine_blend_axis(128), (1, 2.0 / 255.0));
        assert_eq!(nine_blend_axis(255), (1, 1.0));
        let x = |blends: usize, blending: [u8; 2]| {
            let mdl = stepped_model(&[("a", -1)], 1, blends, 1);
            let params = BoneEvalParams {
                blending,
                ..BoneEvalParams::default()
            };
            local_x(&mdl, &params, None)[0]
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        near(x(9, [0, 0]), 0.0);
        near(x(9, [255, 0]), 2.0);
        near(x(9, [0, 255]), 6.0);
        near(x(9, [51, 178]), 0.4 + 3.0 + 3.0 * 0.4);
        near(x(4, [51, 0]), 0.2);
        near(x(4, [51, 255]), 2.2);
        near(x(2, [51, 255]), 0.2);
        near(x(3, [255, 255]), 1.0);
    }

    /// `client.dll` `0x1004bf5c..0x1004bfb4` and `0x1004aed0`.
    #[test]
    fn a_walking_player_turns_the_body_and_blends_both_sequences_alike() {
        let mdl = stepped_model(&[("Bip01 Spine", -1)], 5, 9, 1);
        let pose = |gait: Option<usize>, blending, prev: Option<f32>, prev_blending| {
            let params = BoneEvalParams {
                blending: [blending, 0],
                gait: gait.map(|g| (g, 0.0)),
                prev_sequence: prev.map(|weight| (1, 0.0, true, weight)),
                ..BoneEvalParams::default()
            };
            local_x(&mdl, &params, prev_blending)[0]
        };
        assert_eq!(
            pose(Some(3), 126, None, None),
            pose(Some(4), 100, None, None)
        );
        assert_eq!(pose(Some(3), 20, None, None), 0.0);
        let whole = Some(1.0);
        let old = Some([0, 0]);
        assert_eq!(pose(Some(4), 255, whole, old), 12.0);
        assert_eq!(pose(None, 255, whole, old), 10.0);
    }

    /// `client.dll` `0x10066910`.
    #[test]
    fn a_frame_after_the_last_one_is_the_first() {
        let mdl = stepped_model(&[("a", -1)], 1, 1, 9);
        let x = |frame| {
            let params = BoneEvalParams {
                frame,
                ..BoneEvalParams::default()
            };
            local_x(&mdl, &params, None)[0]
        };
        assert_eq!([x(0.0), x(2.5), x(8.0)], [0.0, 0.3125, 1.0]);
        assert_eq!([x(8.1), x(20.0), x(-0.5), x(f32::NAN)], [0.0; 4]);
    }

    #[test]
    fn a_gait_gives_the_root_the_pelvis_and_the_legs_whole() {
        // 4-bone rig: 0=Bip01, 1=Bip01 Pelvis, 2=Bip01 Spine, 3=Bip01 L Calf
        let bone = |name: &str, parent: i32, default_pos: Vec3| MdlBone {
            name: name.to_string(),
            parent,
            bonecontroller: [-1; 6],
            default_pos,
            default_rot: Vec3::ZERO,
            pos_scale: Vec3::ONE,
            rot_scale: Vec3::ONE,
        };
        let make_anim = |vals: [(Vec3, Vec3); 4]| -> Vec<MdlBoneAnim> {
            vals.into_iter()
                .map(|(p, r)| MdlBoneAnim {
                    frames: vec![[p.x, p.y, p.z, r.x, r.y, r.z]],
                })
                .collect()
        };
        let bones = vec![
            bone("Bip01", -1, Vec3::ZERO),
            bone("Bip01 Pelvis", 0, Vec3::new(0.0, 0.0, 36.0)),
            bone("Bip01 Spine", 1, Vec3::new(0.0, 0.0, 8.0)),
            bone("Bip01 L Calf", 1, Vec3::new(0.0, 4.0, -18.0)),
        ];
        // Seq 0 (upper aim): Pelvis yaw = +35 deg (~0.61 rad), Spine yaw = +15 deg, Calf = 0
        let seq_upper = MdlSequence {
            label: "ref_aim_ak47".into(),
            fps: 30.0,
            flags: 1,
            num_frames: 1,
            num_blends: 1,
            blend_type: [0, 0],
            blend_start: [0.0, 0.0],
            blend_end: [0.0, 0.0],
            seqgroup: 0,
            anim_index: 0,
            events: Vec::new(),
            bone_anims: make_anim([
                (Vec3::ZERO, Vec3::ZERO),
                (Vec3::ZERO, Vec3::new(0.0, 0.0, 35.0f32.to_radians())),
                (Vec3::ZERO, Vec3::new(0.0, 0.0, 15.0f32.to_radians())),
                (Vec3::ZERO, Vec3::ZERO),
            ]),
            blends: Vec::new(),
        };
        // Seq 1 (gait crouchrun): Root moves +80u X & -16u Z, Pelvis at Z=-14u with yaw 0, Calf swings +0.7 rad
        let seq_gait = MdlSequence {
            label: "crouchrun".into(),
            fps: 30.0,
            flags: 1,
            num_frames: 1,
            num_blends: 1,
            blend_type: [0, 0],
            blend_start: [0.0, 0.0],
            blend_end: [0.0, 0.0],
            seqgroup: 0,
            anim_index: 1,
            events: Vec::new(),
            bone_anims: make_anim([
                (Vec3::new(80.0, 25.0, -16.0), Vec3::ZERO),
                (Vec3::new(0.0, 0.0, -14.0), Vec3::ZERO),
                (Vec3::ZERO, Vec3::ZERO),
                (Vec3::ZERO, Vec3::new(0.0, 0.7, 0.0)),
            ]),
            blends: Vec::new(),
        };
        // Seq 2 (prev upper shoot): Spine pitched +0.6 rad, Calf pitched -0.9 rad (must NOT leak to legs!)
        let seq_prev = MdlSequence {
            label: "ref_shoot_ak47".into(),
            fps: 30.0,
            flags: 0,
            num_frames: 1,
            num_blends: 1,
            blend_type: [0, 0],
            blend_start: [0.0, 0.0],
            blend_end: [0.0, 0.0],
            seqgroup: 0,
            anim_index: 2,
            events: Vec::new(),
            bone_anims: make_anim([
                (Vec3::ZERO, Vec3::ZERO),
                (Vec3::ZERO, Vec3::new(0.0, 0.0, -25.0f32.to_radians())),
                (Vec3::ZERO, Vec3::new(0.0, 0.6, 0.0)),
                (Vec3::ZERO, Vec3::new(0.0, -0.9, 0.0)),
            ]),
            blends: Vec::new(),
        };
        let mdl = StudioModel {
            name: "synth_player.mdl".into(),
            bones,
            controllers: Vec::new(),
            attachments: Vec::new(),
            hitboxes: Vec::new(),
            sequences: vec![seq_upper, seq_gait, seq_prev],
            seq_groups: Vec::new(),
            textures: Vec::new(),
            skin_families: Vec::new(),
            bodyparts: Vec::new(),
        };

        let no_prev = mdl.evaluate_bones_full(&BoneEvalParams {
            sequence: 0,
            gait: Some((1, 0.0)),
            ..BoneEvalParams::default()
        });
        let with_prev = mdl.evaluate_bones_full(&BoneEvalParams {
            sequence: 0,
            gait: Some((1, 0.0)),
            prev_sequence: Some((2, 0.0, false, 0.5)),
            ..BoneEvalParams::default()
        });

        // 1. The root stands where the gait puts it.
        let root_pos = no_prev[0].w_axis.truncate();
        assert!(root_pos.abs_diff_eq(Vec3::new(80.0, 25.0, -16.0), 1e-4));

        // 2. The pelvis has the position (36 - 14 - 16) and the rotation of the gait.
        let pelvis = Mat4::from_translation(Vec3::new(80.0, 25.0, 6.0));
        assert!(no_prev[1].abs_diff_eq(pelvis, 1e-4), "{:?}", no_prev[1]);

        // 3. Bip01 L Calf must be completely untouched by upper-body `prev_sequence` crossfade,
        // while `Bip01 Spine` MUST crossfade toward `prev_sequence`.
        assert!(
            (no_prev[3] - with_prev[3]).abs_diff_eq(Mat4::ZERO, 1e-5),
            "Calf must be untouched by prev_sequence crossfade when gait is active"
        );
        assert!(
            !(no_prev[2] - with_prev[2]).abs_diff_eq(Mat4::ZERO, 1e-3),
            "Spine should crossfade with prev_sequence"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn steam_urban_leet_hostage_root_xy_gait_split_prev_seq_and_controllers() {
        let Some(vfs) = steam_cstrike_vfs() else {
            return;
        };

        for rel in [
            "models/player/urban/urban.mdl",
            "models/player/leet/leet.mdl",
        ] {
            let bytes = vfs.read_bytes(rel).expect("read player mdl");
            let (bbmin, bbmax) = studio_bounds(&bytes).expect("studio_bounds");
            assert!(
                bbmin.iter().all(|v| v.is_finite())
                    && bbmax.iter().all(|v| v.is_finite())
                    && (bbmax[0] - bbmin[0]) > 20.0
                    && (bbmax[2] - bbmin[2]) > 20.0,
                "{rel}: invalid studio_bounds ({bbmin:?}, {bbmax:?})"
            );
            let mdl = StudioModel::load(&vfs, rel).expect("load player mdl");
            let walk = mdl
                .sequences
                .iter()
                .position(|s| s.label == "walk")
                .unwrap();
            let run = mdl.sequences.iter().position(|s| s.label == "run").unwrap();
            let crouchrun = mdl
                .sequences
                .iter()
                .position(|s| s.label == "crouchrun")
                .unwrap();
            let aim = mdl
                .sequences
                .iter()
                .position(|s| s.label == "ref_aim_ak47")
                .unwrap();
            let shoot = mdl
                .sequences
                .iter()
                .position(|s| s.label == "ref_shoot_ak47")
                .unwrap();

            let walk_bones = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                gait: Some((walk, 10.0)),
                ..BoneEvalParams::default()
            });
            let run_bones = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                gait: Some((run, 10.0)),
                ..BoneEvalParams::default()
            });
            let crouch_bones = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                gait: Some((crouchrun, 10.0)),
                ..BoneEvalParams::default()
            });
            // The root of these keeps its X and Y: the crouched body sits behind the origin.
            for (tag, b, x) in [
                ("walk", &walk_bones, -2.1..0.6),
                ("run", &run_bones, -3.0..0.6),
                ("crouchrun", &crouch_bones, -14.2..-11.7),
            ] {
                let at = b[0].w_axis.x;
                assert!(x.contains(&at), "{rel} {tag}: root x = {at}");
            }
            // Standing hull center is +36u above floor (`Bip01.z` ~ -3u), while crouched hull
            // center is +18u above floor (`Bip01.z` ~ +9.8u in `crouchrun`); `pos.z` MUST be
            // preserved.
            assert!(
                crouch_bones[0].w_axis.z > walk_bones[0].w_axis.z + 6.0
                    && crouch_bones[0].w_axis.z > 5.0,
                "{rel}: Bip01 Z must preserve standing vs crouch pelvis height ({} vs {})",
                walk_bones[0].w_axis.z,
                crouch_bones[0].w_axis.z
            );

            // prev_sequence must NEVER touch lower-body Calf/Foot bones when gait is active.
            let run_with_prev = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                blending: [220, 127],
                gait: Some((run, 10.0)),
                prev_sequence: Some((shoot, 2.0, false, 0.6)),
                ..BoneEvalParams::default()
            });
            let run_no_prev = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                blending: [220, 127],
                gait: Some((run, 10.0)),
                ..BoneEvalParams::default()
            });
            for leg_name in [
                "Bip01 L Thigh",
                "Bip01 L Calf",
                "Bip01 L Foot",
                "Bip01 R Thigh",
                "Bip01 R Calf",
                "Bip01 R Foot",
            ] {
                if let Some(idx) = mdl.bones.iter().position(|b| b.name == leg_name) {
                    assert!(
                        (run_no_prev[idx] - run_with_prev[idx]).abs_diff_eq(Mat4::ZERO, 1e-5),
                        "{rel}: {leg_name} drifted under prev_sequence crossfade"
                    );
                }
            }

            // Upper-body rifle yaw twist across 9-blend horizontal sweep > 20 deg.
            let spine = mdl
                .bones
                .iter()
                .position(|b| b.name == "Bip01 Spine1")
                .unwrap();
            let left_b = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                blending: [0, 127],
                gait: Some((run, 6.0)),
                ..BoneEvalParams::default()
            });
            let right_b = mdl.evaluate_bones_full(&BoneEvalParams {
                sequence: aim,
                blending: [255, 127],
                gait: Some((run, 6.0)),
                ..BoneEvalParams::default()
            });
            let q_l = Quat::from_mat4(&left_b[spine]);
            let q_r = Quat::from_mat4(&right_b[spine]);
            let yaw_span_deg = q_l.angle_between(q_r).to_degrees();
            assert!(
                yaw_span_deg > 20.0,
                "{rel}: upper-body rifle yaw span must exceed 20 deg, got {yaw_span_deg:.2} deg"
            );

            // Mouth bone controller (slot 0 -> index 4, static 0-anim Bone01) must rotate cleanly.
            if let Some(jaw_idx) = mdl
                .bones
                .iter()
                .position(|b| b.bonecontroller.iter().any(|&c| c >= 0))
            {
                let closed = mdl.evaluate_bones_full(&BoneEvalParams {
                    sequence: aim,
                    mouth: 0,
                    ..BoneEvalParams::default()
                });
                let open = mdl.evaluate_bones_full(&BoneEvalParams {
                    sequence: aim,
                    mouth: 255,
                    ..BoneEvalParams::default()
                });
                let jaw_angle = Quat::from_mat4(&closed[jaw_idx])
                    .angle_between(Quat::from_mat4(&open[jaw_idx]))
                    .to_degrees();
                assert!(
                    jaw_angle > 10.0,
                    "{rel}: mouth bone controller must rotate static bone (got {jaw_angle:.2} deg)"
                );
            }
        }

        // Of hostage.mdl only the deaths have an axis of the root (X) set to 0.
        if let Ok(hostage) = StudioModel::load(&vfs, "models/hostage.mdl") {
            let walk = hostage
                .sequences
                .iter()
                .position(|s| s.label == "walk")
                .unwrap_or(0);
            let h_bones = hostage.evaluate_bones_full(&BoneEvalParams {
                sequence: walk,
                frame: 10.0,
                ..BoneEvalParams::default()
            });
            let root_p = h_bones[0].w_axis.truncate();
            assert!((1.6..2.9).contains(&root_p.x), "walk root {root_p:?}");
            let die = hostage
                .sequences
                .iter()
                .position(|s| s.label == "dieforward1")
                .expect("dieforward1");
            let dying = hostage.evaluate_bones(die, 0.0)[0].w_axis;
            let posed = hostage.evaluate_bones_full(&BoneEvalParams {
                sequence: die,
                ..BoneEvalParams::default()
            })[0]
                .w_axis;
            assert_eq!(posed.x, 0.0);
            assert!((posed.y - dying.y).abs() < 1e-4 && (posed.z - dying.z).abs() < 1e-4);
            assert!(
                root_p.z > 15.0,
                "hostage.mdl Bip02 walk must preserve Z height, got {root_p:?}"
            );
            if let Some(head_idx) = hostage
                .bones
                .iter()
                .position(|b| b.bonecontroller.iter().any(|&c| c >= 0))
            {
                let c0 = hostage.evaluate_bones_full(&BoneEvalParams {
                    sequence: walk,
                    controller: [0, 127, 127, 127],
                    ..BoneEvalParams::default()
                });
                let c255 = hostage.evaluate_bones_full(&BoneEvalParams {
                    sequence: walk,
                    controller: [255, 127, 127, 127],
                    ..BoneEvalParams::default()
                });
                let head_span = Quat::from_mat4(&c0[head_idx])
                    .angle_between(Quat::from_mat4(&c255[head_idx]))
                    .to_degrees();
                assert!(
                    head_span > 40.0,
                    "hostage.mdl head bone controller must rotate >40 deg, got {head_span:.2} deg"
                );
            }
        }
    }
}

#[cfg(test)]
mod gap_148_controller_tests {
    use super::*;

    fn bone(name: &str, bonecontroller: [i32; 6], rot_scale: f32) -> MdlBone {
        MdlBone {
            name: name.into(),
            parent: -1,
            bonecontroller,
            default_pos: Vec3::ZERO,
            default_rot: Vec3::ZERO,
            pos_scale: Vec3::ONE,
            rot_scale: Vec3::splat(rot_scale),
        }
    }

    fn ctrl(kind: i32, start: f32, end: f32, index: i32) -> MdlBoneController {
        MdlBoneController {
            bone: 0,
            kind,
            start,
            end,
            rest: 0,
            index,
        }
    }

    /// A model of static (animation-less) bones: the controllers are the only thing that moves them.
    fn model(bones: Vec<MdlBone>, controllers: Vec<MdlBoneController>) -> StudioModel {
        let seq = MdlSequence {
            label: "idle".into(),
            fps: 30.0,
            flags: 1,
            num_frames: 1,
            num_blends: 1,
            blend_type: [0, 0],
            blend_start: [0.0, 0.0],
            blend_end: [0.0, 0.0],
            seqgroup: 0,
            anim_index: 0,
            events: Vec::new(),
            bone_anims: Vec::new(),
            blends: Vec::new(),
        };
        StudioModel {
            name: "gap148.mdl".into(),
            bones,
            controllers,
            attachments: Vec::new(),
            hitboxes: Vec::new(),
            sequences: vec![seq],
            seq_groups: Vec::new(),
            textures: Vec::new(),
            skin_families: Vec::new(),
            bodyparts: Vec::new(),
        }
    }

    fn yaw_deg(m: &Mat4) -> f32 {
        let x = m.x_axis.truncate();
        x.y.atan2(x.x).to_degrees()
    }

    fn eval(mdl: &StudioModel, controller: [u8; 4], mouth: u8) -> Vec<Mat4> {
        mdl.evaluate_bones_full(&BoneEvalParams {
            sequence: 0,
            controller,
            mouth,
            ..BoneEvalParams::default()
        })
    }

    #[test]
    fn gap_148_controller_adj_is_indexed_by_slot_converted_to_radians_and_skips_rot_scale() {
        // Slot 0 reads controller byte 2, slot 1 reads byte 0 (index != slot on purpose).
        let mdl = model(
            vec![
                // rot_scale 0.001 (a real player.mdl value) must not scale the controller.
                bone("a", [-1, -1, -1, -1, -1, 1], 0.001),
                bone("b", [-1, -1, -1, -1, -1, 0], 0.001),
            ],
            vec![
                ctrl(STUDIO_ZR, -45.0, 45.0, 2),
                ctrl(STUDIO_ZR, 0.0, 90.0, 0),
            ],
        );
        let adj = mdl.compute_controller_adj(&[255, 0, 255, 0], 0);
        assert!(
            (adj[0] - 45.0f32.to_radians()).abs() < 1e-5,
            "slot 0: {adj:?}"
        );
        assert!(
            (adj[1] - 90.0f32.to_radians()).abs() < 1e-5,
            "slot 1: {adj:?}"
        );
        let m = eval(&mdl, [255, 0, 255, 0], 0);
        assert!(
            (yaw_deg(&m[0]) - 90.0).abs() < 1e-3,
            "bone a follows slot 1: {}",
            yaw_deg(&m[0])
        );
        assert!(
            (yaw_deg(&m[1]) - 45.0).abs() < 1e-3,
            "bone b follows slot 0: {}",
            yaw_deg(&m[1])
        );
    }

    #[test]
    fn gap_148_neutral_controllers_sit_at_the_middle_of_the_range() {
        let mdl = model(
            vec![bone("a", [-1, -1, -1, -1, -1, 0], 1.0)],
            vec![ctrl(STUDIO_ZR, -40.0, 40.0, 0)],
        );
        // 127/255 is within half a step of the centre: ~ -0.157 deg, never a full deflection.
        let m = eval(&mdl, [127; 4], 0);
        assert!(yaw_deg(&m[0]).abs() < 0.2, "neutral yaw {}", yaw_deg(&m[0]));
    }

    #[test]
    fn gap_148_rloop_controller_wraps_degrees_over_256_steps() {
        let mdl = model(
            vec![bone("a", [-1, -1, -1, -1, -1, 0], 1.0)],
            vec![ctrl(STUDIO_ZR | STUDIO_RLOOP, 10.0, 0.0, 0)],
        );
        // byte 64 of 256 = quarter turn, plus `start`; `end` is ignored for a looping controller.
        let adj = mdl.compute_controller_adj(&[64, 0, 0, 0], 0);
        assert!((adj[0] - 100.0f32.to_radians()).abs() < 1e-5, "{adj:?}");
        let m = eval(&mdl, [64, 0, 0, 0], 0);
        assert!((yaw_deg(&m[0]) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn gap_148_mouth_controller_is_mouthopen_over_64_clamped() {
        // Controller index 4 (>3) is the mouth; a translation type is not converted to radians.
        let mdl = model(
            vec![bone("jaw", [-1, -1, 0, -1, -1, -1], 1.0)],
            vec![ctrl(STUDIO_Z, 0.0, 8.0, 4)],
        );
        let z = |mouth| eval(&mdl, [127; 4], mouth)[0].w_axis.z;
        assert!(z(0).abs() < 1e-5);
        assert!((z(32) - 4.0).abs() < 1e-4, "half open");
        assert!((z(64) - 8.0).abs() < 1e-4, "fully open at 64");
        assert!((z(200) - 8.0).abs() < 1e-4, "clamped at 1.0 above 64");
    }

    #[test]
    fn gap_148_non_xyz_controller_types_leave_adj_zero() {
        // `switch (type & STUDIO_TYPES)` only handles X/Y/Z/XR/YR/ZR.
        let mdl = model(
            vec![bone("a", [0, -1, -1, -1, -1, -1], 1.0)],
            vec![ctrl(STUDIO_LX, 0.0, 10.0, 0)],
        );
        assert_eq!(mdl.compute_controller_adj(&[255; 4], 0)[0], 0.0);
    }

    #[test]
    fn gap_125_studio_bounds_poses_every_bone_with_bone_0_animation_as_retail() {
        // Synthetic IDST v10 MDL with 2 bones, 2 sequences (seq 0 in-file, seq 1 external seqgroup=1),
        // and 1 bodypart/submodel whose static mesh fits tightly inside [-1, 1]^3.
        // Bone 0 is animated from 0 to (40, 60, 80). Retail (`hw.dll` 0x101f7220) never advances
        // its `mstudioanim_t` pointer, so bone 1 takes the same values times its own scale 2, up
        // to (80, 120, 160): the sequence adds plus and minus half of that, (40, 60, 80).
        // Bone 1's own animation is poisoned: a reader that uses it gets 30000 * 2 / 2.
        // Deliberately write sentinel poison values at the legacy buggy offsets (+44, +60, +64)
        // in mstudioseqdesc_t to verify the true offsets (+56 numframes, +124 animindex, +156 seqgroup).
        let bone_off = 256usize;
        let seq_off = bone_off + 2 * 112; // 480
        let bp_off = seq_off + 2 * 176; // 832
        let model_off = bp_off + 76; // 908
        let vert_off = model_off + 112; // 1020
        let anim_off = vert_off + 2 * 12; // 1044 (2 * 12B mstudioanim_t)
        let rle_off = anim_off + 2 * 12; // 1068
        let mut data = vec![0u8; rle_off + 64];

        data[0..4].copy_from_slice(MDL_MAGIC);
        data[4..8].copy_from_slice(&MDL_VERSION.to_le_bytes());
        // num_bones=2, bone_index
        data[140..144].copy_from_slice(&2i32.to_le_bytes());
        data[144..148].copy_from_slice(&(bone_off as i32).to_le_bytes());
        // num_seq=2, seq_index
        data[164..168].copy_from_slice(&2i32.to_le_bytes());
        data[168..172].copy_from_slice(&(seq_off as i32).to_le_bytes());
        // num_bodyparts=1, bodypart_index
        data[204..208].copy_from_slice(&1i32.to_le_bytes());
        data[208..212].copy_from_slice(&(bp_off as i32).to_le_bytes());

        // Bone 0 (parent -1, default pos 0, scale 1) and Bone 1 (parent 0, default pos 0, scale 2).
        for (j, (parent, scale)) in [(-1i32, 1.0f32), (0i32, 2.0f32)].into_iter().enumerate() {
            let bo = bone_off + j * 112;
            data[bo + 32..bo + 36].copy_from_slice(&parent.to_le_bytes());
            for c in 0..6 {
                data[bo + 40 + c * 4..bo + 44 + c * 4].copy_from_slice(&(-1i32).to_le_bytes());
                data[bo + 88 + c * 4..bo + 92 + c * 4].copy_from_slice(&scale.to_le_bytes());
            }
        }

        // Sequence 0: seqgroup=0 at +156, numframes=2 at +56, animindex=anim_off at +124.
        // Poison old buggy offsets (+44, +60, +64) with invalid/huge integers.
        data[seq_off + 44..seq_off + 48].copy_from_slice(&999_999i32.to_le_bytes());
        data[seq_off + 56..seq_off + 60].copy_from_slice(&2i32.to_le_bytes());
        data[seq_off + 60..seq_off + 64].copy_from_slice(&999_999i32.to_le_bytes());
        data[seq_off + 64..seq_off + 68].copy_from_slice(&1i32.to_le_bytes());
        data[seq_off + 124..seq_off + 128].copy_from_slice(&(anim_off as i32).to_le_bytes());
        data[seq_off + 156..seq_off + 160].copy_from_slice(&0i32.to_le_bytes());

        // Sequence 1: seqgroup=1 (external IDSQ) with an animindex outside the file: not readable.
        let s1 = seq_off + 176;
        data[s1 + 56..s1 + 60].copy_from_slice(&4i32.to_le_bytes());
        data[s1 + 124..s1 + 128].copy_from_slice(&(0x10_0000i32).to_le_bytes());
        data[s1 + 156..s1 + 160].copy_from_slice(&1i32.to_le_bytes());

        // Bodypart 0 -> 1 submodel -> 2 static vertices: (-1,-1,-1) and (1,1,1).
        data[bp_off + 64..bp_off + 68].copy_from_slice(&1i32.to_le_bytes());
        data[bp_off + 72..bp_off + 76].copy_from_slice(&(model_off as i32).to_le_bytes());
        data[model_off + 80..model_off + 84].copy_from_slice(&2i32.to_le_bytes());
        data[model_off + 88..model_off + 92].copy_from_slice(&(vert_off as i32).to_le_bytes());
        for (k, v) in [[-1.0f32, -1.0, -1.0], [1.0, 1.0, 1.0]]
            .into_iter()
            .enumerate()
        {
            let vo = vert_off + k * 12;
            data[vo..vo + 4].copy_from_slice(&v[0].to_le_bytes());
            data[vo + 4..vo + 8].copy_from_slice(&v[1].to_le_bytes());
            data[vo + 8..vo + 12].copy_from_slice(&v[2].to_le_bytes());
        }

        // Both `mstudioanim_t` point to one run each per channel: valid=2, total=2, two values.
        let mut run = |bone: usize, chan: usize, target: i16| {
            let anim = anim_off + bone * 12;
            let ch_pos = rle_off + (bone * 3 + chan) * 6;
            let rel = (ch_pos - anim) as u16;
            data[anim + chan * 2..anim + chan * 2 + 2].copy_from_slice(&rel.to_le_bytes());
            data[ch_pos] = 2;
            data[ch_pos + 1] = 2;
            data[ch_pos + 4..ch_pos + 6].copy_from_slice(&target.to_le_bytes());
        };
        for (chan, target) in [40i16, 60, 80].into_iter().enumerate() {
            run(0, chan, target);
            run(1, chan, 30_000);
        }

        let (mins, maxs) = studio_bounds(&data).expect("studio_bounds must parse valid MDL");
        // What the original function returns for these bytes (run in an emulator).
        assert_eq!(mins, [-40.0, -60.0, -80.0]);
        assert_eq!(maxs, [40.0, 60.0, 80.0]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gap_125_retail_studio_bounds_equal_the_original_function_bit_for_bit() {
        let Some(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()).ok() else {
            if std::env::var("CS16_REQUIRE_RETAIL").as_deref() == Ok("1") {
                panic!("CS16_REQUIRE_RETAIL=1 set but retail Half-Life/cstrike assets not found");
            }
            eprintln!("skipping gap_125 retail MDL bounds test: retail assets absent");
            return;
        };
        // Bits of `mins` and `maxs` from `hw.dll` 10210's own function (0x101f7220) run in an
        // emulator on the stock files.
        let expected: [(&str, [u32; 3], [u32; 3]); 9] = [
            (
                "models/p_c4.mdl",
                [0xc0da_70a0, 0xc0d8_68ed, 0xc164_edb7],
                [0x40da_70a0, 0x40d8_68ed, 0x4164_edb7],
            ),
            (
                "models/p_ak47.mdl",
                [0xc199_f67d, 0xbfbd_a893, 0xc1a0_f752],
                [0x4199_f67d, 0x4137_0a3d, 0x41e6_7ae1],
            ),
            (
                "models/p_sg550.mdl",
                [0xc1f6_6401, 0xc0d7_326a, 0xc1a2_bd24],
                [0x41f6_6401, 0x40f5_c28f, 0x41f3_ae14],
            ),
            (
                "models/p_m249.mdl",
                [0xc1be_5fa2, 0xc116_f4a8, 0xc19f_b311],
                [0x41c2_0000, 0x4116_f4a8, 0x419f_b311],
            ),
            (
                "models/player/gign/gign.mdl",
                [0xc214_5044, 0xc1b7_5cac, 0xc223_5a5b],
                [0x4214_5044, 0x41b7_5cac, 0x4223_5a5b],
            ),
            (
                "models/player/arctic/arctic.mdl",
                [0xc214_5044, 0xc1bb_a8aa, 0xc223_5a5b],
                [0x4214_5044, 0x41bb_a8aa, 0x4223_5a5b],
            ),
            (
                "models/shield/p_shield_deagle.mdl",
                [0xc178_51ec, 0xc0fb_3333, 0xc255_0000],
                [0x4178_28f6, 0x4070_a3d7, 0x41bc_bca4],
            ),
            (
                "models/w_ak47.mdl",
                [0xbf95_c28f, 0xbf61_47ae, 0xc0fa_e148],
                [0x3fa2_8f5c, 0x4136_e148, 0x41e6_7ae1],
            ),
            (
                "models/w_c4.mdl",
                [0xc067_0a3d, 0xc0e9_47ae, 0xc024_7ae1],
                [0x4033_3333, 0x40c9_eb85, 0x4029_999a],
            ),
        ];
        for (path, mins, maxs) in expected {
            let bytes = vfs
                .read_bytes(path)
                .unwrap_or_else(|e| panic!("read {path}: {e}"));
            let ours = studio_bounds(&bytes)
                .unwrap_or_else(|| panic!("studio_bounds returned None for retail {path}"));
            assert_eq!(
                (ours.0.map(f32::to_bits), ours.1.map(f32::to_bits)),
                (mins, maxs),
                "{path}: {ours:?}"
            );
        }
    }

    #[test]
    fn sec_mdl_1_sequence_event_index_at_eof_does_not_overallocate() {
        // Construct a minimal valid MDL v10 file with 256 sequences each claiming
        // `num_events = i32::MAX` at `event_index = len` (`present_events == 0`).
        // Before MDL-1, each sequence reserved `len / 76` entries bypassing `DecodeBudget`.
        let num_seqs = 256usize;
        let header_size = 244usize;
        let seq_table_off = header_size;
        let file_len = seq_table_off + num_seqs * 176;
        let mut data = vec![0u8; file_len];
        data[0..4].copy_from_slice(b"IDST");
        data[4..8].copy_from_slice(&10i32.to_le_bytes());
        data[72..76].copy_from_slice(&(file_len as i32).to_le_bytes());
        // numseq @ 164, seqindex @ 168
        data[164..168].copy_from_slice(&(num_seqs as i32).to_le_bytes());
        data[168..172].copy_from_slice(&(seq_table_off as i32).to_le_bytes());
        for s in 0..num_seqs {
            let base = seq_table_off + s * 176;
            // fps @ +32
            data[base + 32..base + 36].copy_from_slice(&30.0f32.to_le_bytes());
            // numevents @ +48, eventindex @ +52
            data[base + 48..base + 52].copy_from_slice(&i32::MAX.to_le_bytes());
            data[base + 52..base + 56].copy_from_slice(&(file_len as i32).to_le_bytes());
            // numframes @ +56
            data[base + 56..base + 60].copy_from_slice(&1i32.to_le_bytes());
            // numblends @ +120
            data[base + 120..base + 124].copy_from_slice(&1i32.to_le_bytes());
        }

        let mdl = StudioModel::parse(&data).expect("parse should succeed with 0 present events");
        assert_eq!(mdl.sequences.len(), num_seqs);
        for seq in &mdl.sequences {
            assert_eq!(seq.events.len(), 0);
            assert_eq!(
                seq.events.capacity(),
                0,
                "events Vec must not over-allocate from full file len when present_events == 0"
            );
        }
    }
}
