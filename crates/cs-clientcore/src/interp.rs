//! Interpolation of the entities of the newest frame and the list of what the renderer draws.
//!
//! Ported from Xash3D FWGS (GPL-3.0-or-later; read 2026-11-23): `engine/client/cl_frame.c`
//! (`CL_FindInterpolationUpdates`, `CL_PureOrigin`, `CL_InterpolateModel`,
//! `CL_ComputePlayerOrigin`, `CL_ParametricMove`, `CL_LinkPlayers`, `CL_LinkPacketEntities`,
//! `CL_LinkCustomEntity`, `CL_AddVisibleEntity`) and `engine/client/cl_main.c`
//! (`CL_ComputeClientInterpolationAmount`: the bounds of `ex_interp`), then corrected against
//! hw.dll of build 10210, which blends angles one by one and works in single precision.
//!
//! The render time of an entity is `cl.time - ex_interp`. Players other than the local one are
//! interpolated between the two position-history entries that bracket it and extrapolated up
//! to 1.2 intervals past the newest (`CL_PureOrigin`); other entities are interpolated and
//! never extrapolated (`CL_InterpolateModel`). The local player is not interpolated: its
//! origin is the predicted one the caller passes in [`EmitInputs::simorg`].
//!
//! Host features. Xash3D asks the client library for `ENGINE_COMPUTE_STUDIO_LERP` and
//! `ENGINE_STEP_POSHISTORY_LERP`; a GoldSrc client library gets both (the source comments the
//! second one "in GoldSrc this is done for cstrike and czero"), which is this crate's default
//! (assumption; the host-feature table was not fetched). With the first one the studio
//! renderer moves a model between its latched and current state itself (`R_StudioLerpMovement`,
//! in the renderer: [`VisibleEntity::studio_lerp`] marks the entities it applies to).
//! `CL_AddEntityEffects` / `CL_AddModelEffects` (dynamic lights, particle effects of the effect
//! bits) are not here: they belong to the effects code.

use cs_proto48::delta::GoldSrcEntityState;
use cs_proto48::messages::ENTITY_NORMAL;
use glam::Vec3;

use crate::cvars::ClientCvars;
use crate::entities::{
    ClientEntity, EFLAG_SLERP, EntityStore, HISTORY_MASK, ModelKind, PositionHistory, ef,
    entity_custom_lerp, movetype, normalize_angles,
};
use crate::frames::{ClientClock, Frame};

/// `MIN_UPDATERATE`, `MAX_UPDATERATE`, `DEFAULT_UPDATERATE`, `MAX_EX_INTERP*_MS` (`hw.dll:0x101a3c79`).
pub(crate) const MIN_UPDATERATE: f32 = 10.0;
pub(crate) const MAX_UPDATERATE: f32 = 102.0;
const DEFAULT_UPDATERATE: f32 = 20.0;
const MAX_EX_INTERP_MS: i32 = 100;
const MAX_EX_INTERP_SPECTATOR_MS: i32 = 200;

/// The least and the most `ex_interp` in whole milliseconds: one server update, and 100 or 200.
pub(crate) fn interp_bounds(updaterate: f32, spectator_or_hltv: bool) -> (i32, i32) {
    // A `cl_updaterate` below 10 becomes "20", not its default.
    let updaterate = if updaterate >= MIN_UPDATERATE {
        updaterate.min(MAX_UPDATERATE)
    } else {
        DEFAULT_UPDATERATE
    };
    let max = if spectator_or_hltv {
        MAX_EX_INTERP_SPECTATOR_MS
    } else {
        MAX_EX_INTERP_MS
    };
    (((1000.0 / updaterate) as i32).max(1), max)
}

/// The milliseconds an `ex_interp` out of bounds is forced to; one more or less is let through.
pub(crate) fn interp_refused(interp: f32, (min, max): (i32, i32)) -> Option<i32> {
    let ms = (interp * 1000.0) as i32;
    if ms.saturating_add(1) < min {
        Some(min)
    } else if ms.saturating_sub(1) > max {
        Some(max)
    } else {
        None
    }
}

/// The switches the interpolation reads.
#[derive(Debug, Clone, PartialEq)]
pub struct InterpSettings {
    /// `ex_interp` after `CL_ComputeClientInterpolationAmount` bounded it: seconds in the
    /// past entities are drawn at.
    pub interp: f32,
    /// `cl_nointerp`.
    pub nointerp: bool,
    /// `r_bmodelinterp` (default 1).
    pub bmodel_interp: bool,
    /// `cl_fixmodelinterpolationartifacts` (default 1).
    pub fix_model_interp_artifacts: bool,
    /// `ENGINE_COMPUTE_STUDIO_LERP`.
    pub compute_studio_lerp: bool,
    /// `ENGINE_STEP_POSHISTORY_LERP`.
    pub step_poshistory_lerp: bool,
    /// The server is on this machine (`NET_IsLocalAddress`): `MOVETYPE_STEP` entities are
    /// then not lerped from the position history.
    pub remote_is_local: bool,
    /// `cls.timedemo`: everything but the players stands where the newest update has it.
    pub timedemo: bool,
    /// Spectator or HLTV playback: raises upper `ex_interp` limit to 200 ms (`hw.dll:0x101a3c79`).
    pub spectator_or_hltv: bool,
}

impl Default for InterpSettings {
    fn default() -> Self {
        Self {
            interp: 0.1,
            nointerp: false,
            bmodel_interp: true,
            fix_model_interp_artifacts: true,
            compute_studio_lerp: true,
            step_poshistory_lerp: true,
            remote_is_local: false,
            timedemo: false,
            spectator_or_hltv: false,
        }
    }
}

impl InterpSettings {
    /// Reads `ex_interp`, `cl_nointerp` and `cl_updaterate` and bounds the interpolation time
    /// as `hw.dll:FUN_101a3a40` does ([`interp_bounds`], [`interp_refused`]).
    pub fn apply_cvars(&mut self, cvars: &ClientCvars) {
        let bounds = interp_bounds(cvars.float("cl_updaterate"), self.spectator_or_hltv);
        let interp = cvars.float("ex_interp");
        self.interp = interp_refused(interp, bounds).map_or(interp, |ms| ms as f32 / 1000.0);
        self.nointerp = cvars.float("cl_nointerp") > 0.0;
        self.bmodel_interp = cvars.float("r_bmodelinterp") != 0.0;
        self.fix_model_interp_artifacts = cvars.float("cl_fixmodelinterpolationartifacts") != 0.0;
    }
}

/// The renderer's entity kinds (`ET_*`) the frame produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    /// `ET_NORMAL`.
    Normal,
    /// `ET_PLAYER`.
    Player,
    /// `ET_BEAM`.
    Beam,
}

/// What the renderer needs of one entity of the frame.
#[derive(Debug, Clone, PartialEq)]
pub struct VisibleEntity {
    pub number: u16,
    pub kind: EntityKind,
    pub model: ModelKind,
    pub modelindex: u16,
    /// Where to draw it, after interpolation.
    pub origin: Vec3,
    pub angles: Vec3,
    pub frame: f32,
    pub sequence: u16,
    pub rendermode: u8,
    pub renderamt: u8,
    pub renderfx: u8,
    pub rendercolor: [u8; 3],
    /// The entity is the local player: a first-person view does not draw it.
    pub local_player: bool,
    /// The studio renderer lerps this model's movement itself (`R_StudioLerpMovement`) from
    /// `latched` and `state`.
    pub studio_lerp: bool,
    pub latched: crate::entities::Latched,
    /// The current state with the fix-ups the link pass applies (render colour, follow).
    pub state: GoldSrcEntityState,
}

/// What the caller knows that the frame does not.
#[derive(Debug, Clone, Default)]
pub struct EmitInputs {
    /// `cl.simorg`: where the prediction puts the local player. `None`: the origin of the
    /// server's state (assumption: Xash3D's value without prediction was not read).
    pub simorg: Option<Vec3>,
    /// `cl.local.moving && cl.local.onground`: the entity the local player stands on, which is
    /// not interpolated (the player rides it, the prediction moves it).
    pub standing_on: Option<u16>,
}

/// What [`emit_entities`] produced.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EmitResult {
    /// Players first, then the other entities, each by number (`CL_LinkPlayers`,
    /// `CL_LinkPacketEntities`).
    pub entities: Vec<VisibleEntity>,
    /// The `EF_*` bits of the local player in the newest frame, also when it is not drawn.
    pub own_effects: u32,
    /// The newest frame cannot be drawn: no entity and no temporary entity is in the picture.
    pub no_frame: bool,
}

// ---- blending ---------------------------------------------------------------------------

/// The way from angle `from` to angle `to` the short way round, `frac` of it done. The original
/// blends each angle on its own (hw.dll `0x101d8e60` for players, `0x1019daf0` for the rest).
fn lerp_angles(from: Vec3, to: Vec3, frac: f32) -> Vec3 {
    let blend = |from: f32, to: f32| {
        let mut d = to - from;
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        d * frac + from
    };
    normalize_angles(Vec3::new(
        blend(from.x, to.x),
        blend(from.y, to.y),
        blend(from.z, to.z),
    ))
}

/// `VectorMA( base, frac, delta, out )` (hw.dll `0x101d9f70`).
fn vector_ma(base: Vec3, frac: f32, delta: Vec3) -> Vec3 {
    delta * frac + base
}

/// `VectorAngles`.
pub(crate) fn vector_angles(forward: Vec3) -> Vec3 {
    let (yaw, pitch);
    if forward.y == 0.0 && forward.x == 0.0 {
        yaw = 0.0;
        pitch = if forward.z > 0.0 { 90.0 } else { 270.0 };
    } else {
        let mut y = forward.y.atan2(forward.x) * 180.0 / std::f32::consts::PI;
        if y < 0.0 {
            y += 360.0;
        }
        let tmp = (forward.x * forward.x + forward.y * forward.y).sqrt();
        let mut p = forward.z.atan2(tmp) * 180.0 / std::f32::consts::PI;
        if p < 0.0 {
            p += 360.0;
        }
        yaw = y;
        pitch = p;
    }
    Vec3::new(pitch, yaw, 0.0)
}

// ---- interpolation ----------------------------------------------------------------------

/// `CL_FindInterpolationUpdates` (hw.dll `0x101a0920`): the two history entries around
/// `targettime`, newer first.
///
/// Quirk kept: the search starts one entry behind the newest, so a target that is newer than
/// the newest entry still finds the pair (newest, one before) and the fraction runs past 1. The
/// same pair stands for a target older than everything remembered.
fn find_interpolation_updates(
    ent: &ClientEntity,
    targettime: f32,
) -> (PositionHistory, PositionHistory) {
    let at = |back: u32| ent.ph[(ent.current_position.wrapping_sub(back) & HISTORY_MASK) as usize];
    if at(0).animtime >= targettime {
        for i in 1..(crate::entities::HISTORY_MAX as u32 - 1) {
            let older = at(i);
            if older.animtime == 0.0 {
                break;
            }
            if older.animtime < targettime {
                return (at(i - 1), older);
            }
        }
    }
    (at(0), at(1))
}

/// `CL_PureOrigin` (hw.dll `0x101a0a10`): where a player is at time `t`: interpolated, and
/// extrapolated up to 1.2 intervals.
fn pure_origin(ent: &ClientEntity, t: f32) -> (Vec3, Vec3) {
    let (newer, older) = find_interpolation_updates(ent, t);
    if newer.animtime == 0.0 {
        // No backup found.
        return (older.origin, older.angles);
    }
    let frac = if newer.animtime == older.animtime {
        1.0
    } else {
        ((t - older.animtime) / (newer.animtime - older.animtime)).clamp(0.0, 1.2)
    };
    (
        vector_ma(older.origin, frac, newer.origin - older.origin),
        lerp_angles(
            normalize_angles(older.angles),
            normalize_angles(newer.angles),
            frac,
        ),
    )
}

/// `CL_ComputePlayerOrigin`: interpolates a player that is not the local one.
// Task 5 hook: `pub(crate)` so the predictor can pose the other players.
pub(crate) fn compute_player_origin(ent: &mut ClientEntity, time: f64, settings: &InterpSettings) {
    if !ent.player {
        return;
    }
    if settings.nointerp {
        let newest = ent.ph[(ent.current_position & HISTORY_MASK) as usize];
        ent.angles = newest.angles;
        ent.origin = newest.origin;
        return;
    }
    let targettime = (time - f64::from(settings.interp)) as f32;
    let (origin, angles) = pure_origin(ent, targettime);
    ent.angles = angles;
    ent.origin = origin;
}

/// `CL_InterpolateModel` (hw.dll `0x1019daf0`): interpolates any other entity; `false` when its
/// history does not reach back to the render time. Such an entity, a gun that was just dropped
/// or a grenade that was just thrown, is not in the picture for its first `ex_interp`.
fn interpolate_model(
    ent: &mut ClientEntity,
    time: f64,
    max_clients: u8,
    settings: &InterpSettings,
    standing_on: Option<u16>,
) -> bool {
    ent.origin = ent.curstate.origin;
    ent.angles = ent.curstate.angles;

    if settings.timedemo || ent.model.is_none() {
        return true;
    }
    if max_clients <= 1 {
        return true;
    }
    if ent.model == Some(ModelKind::Brush) && !settings.bmodel_interp {
        return true;
    }
    if standing_on == Some(ent.index) {
        return true;
    }

    let t = (time - f64::from(settings.interp)) as f32;
    let (newer, older) = find_interpolation_updates(ent, t);
    let since = t - older.animtime;
    if since < 0.0 {
        return false;
    }
    let from_nowhere = older.origin == Vec3::ZERO && newer.origin != Vec3::ZERO;
    if older.animtime == 0.0 || from_nowhere {
        ent.origin = newer.origin;
        ent.angles = newer.angles;
        return false;
    }
    if newer.animtime == older.animtime {
        ent.origin = newer.origin;
        ent.angles = newer.angles;
        return true;
    }
    let frac = since / (newer.animtime - older.animtime);
    if frac < 0.0 {
        return false;
    }
    let frac = frac.min(1.0);
    ent.origin = vector_ma(older.origin, frac, newer.origin - older.origin);
    ent.angles = lerp_angles(older.angles, newer.angles, frac);
    true
}

/// `CL_ParametricMove`: an entity that flies from `startpos` to `endpos` between two times.
fn parametric_move(ent: &mut ClientEntity, time: f64) {
    let delta = ent.curstate.endpos - ent.curstate.startpos;
    let dt = ent.curstate.impacttime - ent.curstate.starttime;
    if dt != 0.0 {
        let t = if f64::from(ent.lastmove) > time {
            f64::from(ent.lastmove)
        } else {
            time
        };
        let frac = ((t - f64::from(ent.curstate.starttime)) / f64::from(dt)) as f32;
        let frac = frac.clamp(0.0, 1.0);
        ent.curstate.origin = ent.curstate.startpos + delta * frac;
        ent.lastmove = t as f32;
    }
    // Re-aim the projectile.
    let len = delta.length();
    if len > 0.0 {
        ent.curstate.angles = vector_angles(delta / len);
    }
}

// ---- linking ----------------------------------------------------------------------------

fn visible(
    ent: &ClientEntity,
    kind: EntityKind,
    model: ModelKind,
    local_player: bool,
    studio_lerp: bool,
) -> VisibleEntity {
    VisibleEntity {
        number: ent.index,
        kind,
        model,
        modelindex: ent.curstate.modelindex,
        origin: ent.origin,
        angles: ent.angles,
        frame: ent.curstate.frame,
        sequence: ent.curstate.sequence,
        rendermode: ent.curstate.rendermode,
        renderamt: ent.curstate.renderamt,
        renderfx: ent.curstate.renderfx,
        rendercolor: ent.curstate.rendercolor,
        local_player,
        studio_lerp,
        latched: ent.latched.clone(),
        state: ent.curstate.clone(),
    }
}

/// `CL_LinkPlayers`.
fn link_players(
    store: &mut EntityStore,
    frame: &Frame,
    clock: &ClientClock,
    settings: &InterpSettings,
    inputs: &EmitInputs,
    out: &mut EmitResult,
) {
    let local_number = store.local_entity_number();

    if let Some(local) = store.ents.get(&local_number) {
        out.own_effects = local.curstate.effects;
    }

    for number in 1..=u16::from(store.max_clients) {
        // Not present this frame.
        let Some(fe) = frame.entity(number) else {
            continue;
        };
        let state = &fe.state;
        if state.modelindex == 0 || state.effects & ef::NODRAW != 0 {
            continue;
        }
        let Some(ent) = store.ents.get_mut(&number) else {
            continue;
        };
        ent.index = number;
        let is_local = number == local_number;

        if is_local {
            ent.origin = state.origin;
            ent.prevstate.origin = state.origin;
            ent.curstate.origin = state.origin;
            ent.angles = ent.curstate.angles;
        }

        if ent.curstate.effects & ef::NOINTERP != 0 {
            ent.reset_latched_vars(false, clock.mtime[0], clock.time);
        }
        if ent.teleported() {
            ent.latched.prevorigin = ent.curstate.origin;
            ent.latched.prevangles = ent.curstate.angles;
            ent.reset_positions();
        }

        if is_local {
            // The angles stay those of the state (`0x101a0870` leaves the own player out).
            ent.origin = inputs.simorg.unwrap_or(state.origin);
        } else {
            ent.origin = ent.curstate.origin;
            ent.angles = ent.curstate.angles;
            compute_player_origin(ent, clock.time, settings);
        }
        ent.attachment = [ent.origin; 4];

        // `CL_AddVisibleEntity`: no model, nothing to draw.
        if let Some(model) = ent.model {
            out.entities
                .push(visible(ent, EntityKind::Player, model, is_local, false));
        }
    }
}

/// `CL_LinkPacketEntities` (and `CL_LinkCustomEntity` for the beams among them).
fn link_packet_entities(
    store: &mut EntityStore,
    frame: &Frame,
    clock: &ClientClock,
    settings: &InterpSettings,
    inputs: &EmitInputs,
    out: &mut EmitResult,
) {
    let max_clients = store.max_clients;

    for fe in &frame.entities {
        let state = &fe.state;
        // Clients are done in `link_players`.
        if state.number >= 1 && state.number <= u16::from(max_clients) {
            continue;
        }
        // Invisible.
        if state.modelindex == 0 || state.effects & ef::NODRAW != 0 {
            continue;
        }
        let Some(ent) = store.ents.get_mut(&state.number) else {
            continue;
        };

        let Some(model) = ent.model else {
            continue;
        };

        let parametric = ent.is_parametric();

        // The original copies the whole state of the packet again. So the message time that
        // `process_entity_update` gave brushes and flying things lives on in the position
        // history only, and a grenade is animated from the time the server sent.
        ent.curstate.animtime = state.animtime;
        ent.curstate.frame = state.frame;
        let mut interpolate = false;

        if !parametric && ent.curstate.movetype != movetype::COMPOUND {
            if ent.curstate.animtime == ent.prevstate.animtime
                && ent.curstate.origin != ent.prevstate.origin
            {
                ent.lastmove = (clock.time + 0.2) as f32;
            }

            if ent.curstate.eflags & EFLAG_SLERP != 0
                && ent.curstate.animtime != 0.0
                && model == ModelKind::Studio
            {
                // The branch without `STUDIO_INTERPOLATION_FIX`.
                if f64::from(ent.lastmove) >= clock.time {
                    let at = ent.curstate.animtime;
                    ent.reset_latched_vars(true, clock.mtime[0], clock.time);
                    if settings.fix_model_interp_artifacts {
                        ent.latched.prevanimtime = at;
                        ent.curstate.animtime = at;
                    }
                    ent.latched.prevorigin = ent.curstate.origin;
                    ent.latched.prevangles = ent.curstate.angles;
                    if !settings.compute_studio_lerp {
                        // Disable step interpolation in the client library.
                        ent.curstate.movetype = movetype::NONE;
                    }
                } else if settings.compute_studio_lerp {
                    interpolate = true;
                } else {
                    // Restore step interpolation in the client library.
                    ent.curstate.movetype = movetype::STEP;
                }
            }
        }

        if model == ModelKind::Brush {
            interpolate_model(ent, clock.time, max_clients, settings, inputs.standing_on);
        } else {
            if parametric {
                parametric_move(ent, clock.time);
                ent.origin = ent.curstate.origin;
                ent.angles = ent.curstate.angles;
            } else if entity_custom_lerp(ent)
                // In GoldSrc this is done for cstrike and czero (the source's comment).
                || (settings.step_poshistory_lerp
                    && ent.curstate.movetype == movetype::STEP
                    && !settings.remote_is_local)
            {
                if !interpolate_model(ent, clock.time, max_clients, settings, inputs.standing_on) {
                    continue;
                }
            } else {
                // No interpolation right now.
                ent.origin = ent.curstate.origin;
                ent.angles = ent.curstate.angles;
            }
        }
        let studio_lerp = model == ModelKind::Studio && interpolate && settings.compute_studio_lerp;

        if fe.state.entity_type & ENTITY_NORMAL == 0 {
            // `CL_LinkCustomEntity`. Deviation: the source stores the model index in
            // `movetype`, which is a byte here; the renderer reads `modelindex`.
            // The source warns "bad model on beam" for a model that is not a sprite and draws
            // it anyway; so does this.
            ent.latched.prevsequence = ent.curstate.sequence;
            ent.latched.prevorigin = ent.origin;
            ent.latched.prevangles = ent.angles;
            ent.prevstate = ent.curstate.clone();
            out.entities
                .push(visible(ent, EntityKind::Beam, model, false, false));
            continue;
        }

        if model != ModelKind::Brush {
            // "NOTE: never pass sprites with rendercolor '0 0 0' it's a stupid Valve Hammer
            // Editor bug"
            if ent.curstate.rendercolor == [0, 0, 0] {
                ent.curstate.rendercolor = [255, 255, 255];
            }
        }

        // "XASH SPECIFIC"
        if ent.curstate.rendermode == 0 && ent.curstate.renderfx == 0 {
            ent.curstate.renderamt = 255;
        }

        if ent.curstate.aiment != 0 && ent.curstate.movetype != movetype::COMPOUND {
            ent.curstate.movetype = movetype::FOLLOW;
        }

        if ent.curstate.effects & ef::NOINTERP != 0 {
            ent.reset_latched_vars(false, clock.mtime[0], clock.time);
        }
        if ent.teleported() {
            ent.latched.prevorigin = ent.curstate.origin;
            ent.latched.prevangles = ent.curstate.angles;
            ent.reset_positions();
        }
        ent.attachment = [ent.origin; 4];

        out.entities
            .push(visible(ent, EntityKind::Normal, model, false, studio_lerp));
    }
}

/// `CL_EmitEntities` after its guards: players first, then everything else.
pub(crate) fn emit_entities(
    store: &mut EntityStore,
    frame: &Frame,
    clock: &ClientClock,
    settings: &InterpSettings,
    inputs: &EmitInputs,
) -> EmitResult {
    let mut out = EmitResult::default();
    link_players(store, frame, clock, settings, inputs, &mut out);
    link_packet_entities(store, frame, clock, settings, inputs, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cvars::ClientCvars;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).abs().max_element() < 0.05
    }

    #[test]
    fn gap_109_apply_cvars_reads_bmodel_and_artifact_fix_cvars() {
        let mut cvars = ClientCvars::new();
        let mut settings = InterpSettings::default();
        settings.apply_cvars(&cvars);
        assert!(settings.bmodel_interp && settings.fix_model_interp_artifacts);
        cvars.set("r_bmodelinterp", "0");
        cvars.set("cl_fixmodelinterpolationartifacts", "0");
        settings.apply_cvars(&cvars);
        assert!(!settings.bmodel_interp);
        assert!(!settings.fix_model_interp_artifacts);
        assert_eq!(cvars.float("cl_gaitestimation"), 1.0);
    }

    #[test]
    fn gap_109_bmodel_interp_off_draws_brush_at_newest_state() {
        let mut ent = ClientEntity::new(7);
        ent.model = Some(ModelKind::Brush);
        ent.curstate.origin = Vec3::new(100.0, 0.0, 0.0);
        ent.curstate.animtime = 2.0;
        let settings = InterpSettings {
            bmodel_interp: false,
            ..InterpSettings::default()
        };
        assert!(interpolate_model(&mut ent, 2.05, 8, &settings, None));
        assert_eq!(ent.origin, Vec3::new(100.0, 0.0, 0.0));
    }

    #[test]
    fn a_timedemo_draws_every_entity_at_its_newest_state() {
        let mut ent = ClientEntity::new(42);
        ent.model = Some(ModelKind::Studio);
        ent.curstate.origin = Vec3::new(100.0, 0.0, 0.0);
        ent.curstate.animtime = 2.0;
        ent.update_positions();
        ent.reset_positions();
        let mut settings = InterpSettings::default();
        assert!(!interpolate_model(&mut ent, 2.0, 8, &settings, None));
        settings.timedemo = true;
        assert!(interpolate_model(&mut ent, 2.0, 8, &settings, None));
        assert_eq!(ent.origin, Vec3::new(100.0, 0.0, 0.0));
    }

    #[test]
    fn angles_are_blended_one_by_one_the_short_way() {
        let from = Vec3::new(0.0, 170.0, -20.0);
        let to = Vec3::new(40.0, -170.0, 20.0);
        assert_eq!(lerp_angles(from, to, 0.25), Vec3::new(10.0, 175.0, -10.0));
        assert_eq!(lerp_angles(from, to, 0.75), Vec3::new(30.0, -175.0, 10.0));
        assert_eq!(lerp_angles(from, to, 1.0), to);
    }

    #[test]
    fn a_new_flying_thing_shows_after_the_interpolation_time() {
        let settings = InterpSettings::default();
        let mut ent = ClientEntity::new(42);
        ent.model = Some(ModelKind::Studio);
        ent.curstate.movetype = movetype::TOSS;
        ent.curstate.origin = Vec3::new(100.0, 200.0, 64.0);
        ent.curstate.animtime = 10.0;
        ent.update_positions();
        ent.reset_positions();
        let shown =
            |ent: &mut ClientEntity, time| interpolate_model(ent, time, 32, &settings, None);
        assert!(!shown(&mut ent, 10.0));
        assert!(!shown(&mut ent, 10.05));
        ent.curstate.origin = Vec3::new(120.0, 200.0, 56.0);
        ent.curstate.animtime = 10.05;
        ent.update_positions();
        assert!(!shown(&mut ent, 10.09));
        assert!(shown(&mut ent, 10.125));
        assert!(
            close(ent.origin, Vec3::new(110.0, 200.0, 60.0)),
            "{:?}",
            ent.origin
        );
        // Never further than the newest state.
        assert!(shown(&mut ent, 10.4));
        assert_eq!(ent.origin, ent.curstate.origin);
    }

    #[test]
    fn apply_cvars_quantizes_min_ms_resets_low_updaterate_and_caps_spectator() {
        let mut cvars = ClientCvars::new();
        let mut s = InterpSettings::default();

        // Default cl_updaterate = 60 -> min_ms = floor(1000/60) = 16 ms.
        cvars.set("ex_interp", "0.01");
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.016).abs() < 1e-6, "{}", s.interp);

        // cl_updaterate < 10.0 becomes the literal "20" of hw.dll `0x101a3a40` (this test had
        // the cvar's default, 60) -> min_ms = 50 ms.
        cvars.set("cl_updaterate", "5");
        cvars.set("ex_interp", "0.01");
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.05).abs() < 1e-6, "{}", s.interp);

        // Explicit cl_updaterate = 20 -> min_ms = floor(1000/20) = 50 ms, with 1 ms tolerance.
        cvars.set("cl_updaterate", "20");
        cvars.set("ex_interp", "0.0495");
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.0495).abs() < 1e-6, "{}", s.interp);

        // Player caps at 100 ms; spectator/HLTV caps at 200 ms.
        cvars.set("cl_updaterate", "101");
        cvars.set("ex_interp", "0.15");
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.1).abs() < 1e-6, "{}", s.interp);

        s.spectator_or_hltv = true;
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.15).abs() < 1e-6, "{}", s.interp);

        cvars.set("ex_interp", "0.25");
        s.apply_cvars(&cvars);
        assert!((s.interp - 0.2).abs() < 1e-6, "{}", s.interp);
    }
}
