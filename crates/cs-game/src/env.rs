//! Environment, sprite, beam, explosion, fog, weather, lighting, and sound entities
//! ported from ReGameDLL_CS (`effects.cpp`, `lights.cpp`, `sound.cpp`, `globals.cpp`).

use cs_engine::consts::{FL_CUSTOMENTITY, MOVETYPE_NONE, SOLID_NOT};
use cs_engine::{EdictId, EngineApi, MoveFilter, MsgDest};
use cs_proto48::messages::{SND_FL_CHANGE_PITCH, SND_FL_CHANGE_VOL, SND_FL_STOP, svc};
use cs_proto48::tempent::{self, BeamParams, explflag};
use glam::Vec3;

use crate::GameState;
use crate::entity::{GameEntity, UseType};
use crate::grenade::monster_radius_damage;
use crate::menus::atoi;
use crate::messages;
use crate::player::{ATTN_NORM, EF_NODRAW, PITCH_NORM, dmg, player_slot};
use crate::targets::{find_by_targetname, use_targets};
use crate::world::atof;

const SF_SPRITE_STARTON: u32 = 1 << 0;
const SF_SPRITE_ONCE: u32 = 1 << 1;

const SF_BEAM_STARTON: u32 = 1 << 0;
const SF_BEAM_TOGGLE: u32 = 1 << 1;
const SF_BEAM_SPARKSTART: u32 = 1 << 4;
const SF_BEAM_SPARKEND: u32 = 1 << 5;

const SF_SPARK_TOGGLE: u32 = 1 << 5;
const SF_SPARK_STARTON: u32 = 1 << 6;

const SF_SHAKE_EVERYONE: u32 = 1 << 0;

const SF_FADE_IN: u32 = 1 << 0;
const SF_FADE_MODULATE: u32 = 1 << 1;
const SF_FADE_ONLYONE: u32 = 1 << 2;

const SF_EXPL_NODAMAGE: u32 = 1 << 0;
const SF_EXPL_REPEATABLE: u32 = 1 << 1;
const SF_EXPL_NOFIREBALL: u32 = 1 << 2;
const SF_EXPL_NOSMOKE: u32 = 1 << 3;
const SF_EXPL_NOSPARKS: u32 = 1 << 5;

const SF_RENDER_MASKFX: u32 = 1 << 0;
const SF_RENDER_MASKAMT: u32 = 1 << 1;
const SF_RENDER_MASKMODE: u32 = 1 << 2;
const SF_RENDER_MASKCOLOR: u32 = 1 << 3;

const SF_MESSAGE_ONCE: u32 = 1 << 0;
const SF_MESSAGE_ALL: u32 = 1 << 1;

const SF_BLOOD_STREAM: u32 = 1 << 1;

const SF_BUBBLES_STARTOFF: u32 = 1 << 0;

const SF_LIGHT_START_OFF: u32 = 1 << 0;

const SF_AMBIENT_START_SILENT: u32 = 1 << 4;
const SF_AMBIENT_NOT_LOOPING: u32 = 1 << 5;

const SF_SPEAKER_START_SILENT: u32 = 1 << 0;

const CHAN_VOICE: u8 = 2;
const CHAN_BODY: u8 = 4;

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

pub(crate) fn parse_rgb(s: &str) -> [u8; 3] {
    let mut parts = s.split_whitespace().map(|p| atoi(p).clamp(0, 255) as u8);
    [
        parts.next().unwrap_or(255),
        parts.next().unwrap_or(255),
        parts.next().unwrap_or(255),
    ]
}

fn precache_nonempty_model(eng: &mut EngineApi<'_>, model: &str) {
    if !model.is_empty() {
        let _ = eng.precache_model(model);
    }
}

fn precache_nonempty_sound(eng: &mut EngineApi<'_>, sound: &str) {
    if !sound.is_empty() && !sound.starts_with('!') {
        let _ = eng.precache_sound(sound);
    }
}

/// Animated / toggleable map sprite (`env_sprite`, `CSprite`, `mp.dll` Spawn 0x10073540, Use
/// 0x10074d60).
#[derive(Default, Clone)]
pub(crate) struct EnvSprite {
    /// `m_maxFrame`: `MODEL_FRAMES - 1`.
    max_frame: f32,
    /// `m_lastTime`.
    last_time: f32,
    start_on: bool,
    /// Whether `AnimateThink` is the think function (`TurnOn` sets it, `TurnOff` stops it).
    animating: bool,
}

impl EnvSprite {
    /// `CSprite::TurnOn`: shown, and animated when it has a frame rate and frames (or is `ONCE`).
    fn turn_on(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.effects = 0;
        self.animating = false;
        if (v.framerate != 0.0 && self.max_frame > 1.0) || v.spawnflags & SF_SPRITE_ONCE != 0 {
            self.animating = true;
            v.nextthink = now;
            self.last_time = now as f32;
        }
        v.frame = 0.0;
    }

    /// `CSprite::TurnOff`.
    fn turn_off(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        if let Some(v) = eng.ent_mut(id) {
            v.effects = EF_NODRAW;
            v.nextthink = 0.0;
        }
        self.animating = false;
    }
}

impl GameEntity for EnvSprite {
    fn classname(&self) -> &'static str {
        "env_sprite"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let model = key_str(keys, "model").unwrap_or("sprites/glow01.spr");
        precache_nonempty_model(eng, model);
        eng.set_model(id, model);
        let modelindex = eng.ent(id).map_or(0, |v| v.modelindex);
        self.max_frame = eng.model_frames(modelindex) as f32 - 1.0;
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        v.effects = 0;
        v.frame = 0.0;
        let (named, starton) = (
            !v.targetname.is_empty(),
            v.spawnflags & SF_SPRITE_STARTON != 0,
        );
        // Worldcraft only sets y rotation, copy to Z.
        if v.angles.y != 0.0 && v.angles.z == 0.0 {
            v.angles.z = v.angles.y;
            v.angles.y = 0.0;
        }
        self.start_on = !named || starton;
        if self.start_on {
            self.turn_on(eng, id);
        } else {
            self.turn_off(eng, id);
        }
        eng.link_entity(id, false);
        true
    }

    /// `CSprite::Use`: `ShouldToggle(useType, on)`, then `TurnOn` / `TurnOff`.
    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        let on = eng.ent(id).is_some_and(|v| v.effects != EF_NODRAW);
        let want = match use_type {
            UseType::On => true,
            UseType::Off => false,
            UseType::Toggle | UseType::Set => !on,
        };
        if want == on {
            return;
        }
        if want {
            self.turn_on(eng, id);
        } else {
            self.turn_off(eng, id);
        }
    }

    /// `CSprite::AnimateThink` and `Animate`.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if !self.animating {
            return;
        }
        let now = eng.time();
        let delta = now as f32 - self.last_time;
        let max_frame = self.max_frame;
        let mut off = false;
        if let Some(v) = eng.ent_mut(id) {
            v.frame += v.framerate * delta;
            if v.frame > max_frame {
                if v.spawnflags & SF_SPRITE_ONCE != 0 {
                    off = true;
                } else if max_frame > 0.0 {
                    v.frame %= max_frame;
                }
            }
        }
        if off {
            self.turn_off(eng, id);
        }
        if self.animating
            && let Some(v) = eng.ent_mut(id)
        {
            v.nextthink = now + 0.1;
        }
        self.last_time = now as f32;
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.start_on {
            self.turn_on(eng, id);
        } else {
            self.turn_off(eng, id);
        }
    }
}

/// Static glowing sprite (`env_glow`, `CGlow`).
#[derive(Default, Clone)]
pub(crate) struct EnvGlow {
    /// `m_lastTime` and `m_maxFrame`.
    last_time: f64,
    max_frame: f32,
}

impl GameEntity for EnvGlow {
    fn classname(&self) -> &'static str {
        "env_glow"
    }

    /// `CGlow::Spawn`: the render keys and the scale are the engine's.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let now = eng.time();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        v.effects = 0;
        v.frame = 0.0;
        // Not `v.model`: it is empty as long as nothing has precached the sprite.
        let model = key_str(keys, "model").unwrap_or("");
        precache_nonempty_model(eng, model);
        eng.set_model(id, model);
        let index = eng.ent(id).map_or(0, |v| v.modelindex);
        self.max_frame = eng.model_frames(index) as f32 - 1.0;
        self.last_time = now;
        if self.max_frame > 1.0
            && let Some(v) = eng.ent_mut(id)
            && v.framerate != 0.0
        {
            v.nextthink = now + 0.1;
        }
        true
    }

    /// `CGlow::Think` (`0x10074420`) and `Animate`.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        if self.max_frame > 0.0 {
            let elapsed = (now - self.last_time) as f32;
            v.frame = (elapsed * v.framerate + v.frame) % self.max_frame;
        }
        v.nextthink = now + 0.1;
        self.last_time = now;
    }
}

/// Bomb LED glow sprite entity (`env_bombglow`).
#[derive(Default, Clone)]
pub(crate) struct EnvBombGlow {
    active: bool,
}

impl GameEntity for EnvBombGlow {
    fn classname(&self) -> &'static str {
        "env_bombglow"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        precache_nonempty_model(eng, "sprites/ledglow.spr");
        eng.set_model(id, "sprites/ledglow.spr");
        self.active = true;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.scale = 0.35;
        }
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        self.active = match use_type {
            UseType::On => true,
            UseType::Off => false,
            UseType::Toggle | UseType::Set => !self.active,
        };
        if let Some(v) = eng.ent_mut(id) {
            if self.active {
                v.effects &= !EF_NODRAW;
            } else {
                v.effects |= EF_NODRAW;
            }
        }
    }
}

/// Corpse queue ring slot (`bodyque`, `CBodyQue`).
#[derive(Clone)]
pub(crate) struct BodyQue;

impl GameEntity for BodyQue {
    fn classname(&self) -> &'static str {
        "bodyque"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects |= EF_NODRAW;
        }
        true
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if let Some(v) = eng.ent_mut(id) {
            v.modelindex = 0;
            v.effects |= EF_NODRAW;
            v.solid = SOLID_NOT;
        }
    }
}

/// Beam / lightning / laser entity (`beam`, `env_beam`, `env_lightning`, `env_laser`).
#[derive(Clone)]
pub(crate) struct BeamEntity {
    class: &'static str,
    texture: String,
    start_target: String,
    end_target: String,
    /// `m_boltWidth`.
    width: i32,
    noise: u8,
    color: [u8; 3],
    brightness: u8,
    life: f32,
    strike_time: f32,
    damage: f32,
    start_on: bool,
    active: bool,
    toggle: bool,
    /// `CLightning::ServerSide()` (`m_life == 0` and no `SF_BEAM_RING`) of `env_beam` /
    /// `env_lightning`: a beam entity the client draws itself (`FL_CUSTOMENTITY`), no strikes.
    server_side: bool,
    /// `m_speed` (`TextureScroll`) and `m_frameStart` (`framestart`).
    scroll: f32,
    frame_start: f32,
    /// What `BeamUpdateVars` made of the two ends: start and end entity of an entity beam,
    /// or the entity at the far end of an `BEAM_ENTPOINT` beam.
    start_ent: Option<EdictId>,
    end_ent: Option<EdictId>,
    dmg_time: f64,
}

/// `BEAM_POINTS`, `BEAM_ENTPOINT` and `BEAM_ENTS` (`const.h`).
const BEAM_POINTS: u8 = 0;
const BEAM_ENTPOINT: u8 = 1;
const BEAM_ENTS: u8 = 2;
const SF_BEAM_RING: u32 = 1 << 3;
/// `DMG_ENERGYBEAM`.
const DMG_ENERGYBEAM: u32 = 1 << 10;

impl BeamEntity {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            texture: "sprites/laserbeam.spr".to_string(),
            start_target: String::new(),
            end_target: String::new(),
            width: 0,
            noise: 0,
            color: [255, 255, 255],
            brightness: 255,
            life: 0.0,
            strike_time: 1.0,
            damage: 0.0,
            start_on: false,
            active: false,
            toggle: false,
            server_side: false,
            scroll: 0.0,
            frame_start: 0.0,
            start_ent: None,
            end_ent: None,
            dmg_time: 0.0,
        }
    }

    /// `IsPointEntity` (`mp.dll` 0x10070980): no model, or an `info_target`, `info_landmark` or
    /// `path_corner`.
    fn is_point_entity(eng: &EngineApi<'_>, ent: Option<EdictId>) -> bool {
        let Some(v) = ent.and_then(|e| eng.ent(e)) else {
            // A missing end is the world, which has a model.
            return false;
        };
        v.modelindex == 0
            || matches!(
                v.classname.as_str(),
                "info_target" | "info_landmark" | "path_corner"
            )
    }

    /// `CLightning::BeamUpdateVars` (0x1006fe60), run by `Activate` for a server-side beam: the
    /// beam type and its two ends in `origin`, `angles`, `sequence` / `skin` and `owner` /
    /// `aiment`, the width, noise, frame and scroll in `scale`, `body`, `frame` and
    /// `animtime`, then `RelinkBeam`.
    fn beam_update_vars(&mut self, eng: &mut EngineApi<'_>, id: EdictId) {
        let mut start = find_by_targetname(eng, None, &self.start_target);
        let mut end = find_by_targetname(eng, None, &self.end_target);
        let start_point = Self::is_point_entity(eng, start);
        let end_point = Self::is_point_entity(eng, end);
        let texture_index = eng.model_index(&self.texture).unwrap_or(0);
        let mut beam_type = BEAM_ENTS;
        let mut points = false;
        if start_point {
            beam_type = if end_point {
                BEAM_POINTS
            } else {
                BEAM_ENTPOINT
            };
            points = true;
        } else if end_point {
            std::mem::swap(&mut start, &mut end);
            beam_type = BEAM_ENTPOINT;
            points = true;
        }
        let start_origin = start.and_then(|s| eng.ent(s)).map(|v| v.origin);
        let end_origin = end.and_then(|s| eng.ent(s)).map(|v| v.origin);
        self.start_ent = start;
        self.end_ent = end;
        let (width, noise, frame, scroll) =
            (self.width as f32, self.noise, self.frame_start, self.scroll);
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.skin = 0;
        v.sequence = 0;
        v.flags |= FL_CUSTOMENTITY;
        v.modelindex = texture_index;
        v.model = self.texture.clone();
        v.rendermode = beam_type;
        if points {
            if let Some(o) = start_origin {
                v.origin = o;
            }
            if beam_type == BEAM_ENTPOINT {
                // `SetEndEntity`.
                v.skin = end.map_or(0, |e| (e.index & 0x0FFF) as i16);
                v.aiment = end;
            } else if let Some(o) = end_origin {
                // `SetEndPos`.
                v.angles = o;
            }
        } else {
            // `SetStartEntity` / `SetEndEntity`.
            v.sequence = start.map_or(0, |s| s.index & 0x0FFF);
            v.owner = start;
            v.skin = end.map_or(0, |e| (e.index & 0x0FFF) as i16);
            v.aiment = end;
        }
        v.scale = width;
        v.body = noise;
        v.frame = frame;
        v.animtime = scroll;
        let sf = v.spawnflags;
        if sf & 0x80 != 0 {
            v.rendermode = (v.rendermode & 0x0F) | 0x40; // BEAM_FSHADEIN
        } else if sf & 0x100 != 0 {
            v.rendermode = (v.rendermode & 0x0F) | 0x80; // BEAM_FSHADEOUT
        }
        self.relink_beam(eng, id);
    }

    /// `GetStartPos` / `GetEndPos` of the beam entity.
    fn beam_ends(&self, eng: &EngineApi<'_>, id: EdictId) -> Option<(Vec3, Vec3)> {
        let v = eng.ent(id)?;
        let kind = v.rendermode & 0x0F;
        let start = if kind == BEAM_ENTS {
            self.start_ent
                .and_then(|s| eng.ent(s))
                .map_or(v.origin, |s| s.origin)
        } else {
            v.origin
        };
        let end = if kind == BEAM_POINTS || kind == 3 {
            v.angles
        } else {
            self.end_ent
                .and_then(|s| eng.ent(s))
                .map_or(v.angles, |s| s.origin)
        };
        Some((start, end))
    }

    /// `CBeam::RelinkBeam`: the box around both ends, in the beam's own frame.
    fn relink_beam(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some((start, end)) = self.beam_ends(eng, id) else {
            return;
        };
        let Some(origin) = eng.ent(id).map(|v| v.origin) else {
            return;
        };
        eng.set_size(id, start.min(end) - origin, start.max(end) - origin);
        eng.set_origin(id, origin);
    }

    /// `CBeam::DoSparks`: `TE_SPARKS` at the ends the spawn flags ask for.
    fn do_sparks(&self, eng: &mut EngineApi<'_>, start: Vec3, end: Vec3, sf: u32) {
        if sf & SF_BEAM_SPARKSTART != 0 {
            eng.send_temp_entity(MsgDest::Pvs(start), &tempent::sparks(start));
        }
        if sf & SF_BEAM_SPARKEND != 0 {
            eng.send_temp_entity(MsgDest::Pvs(end), &tempent::sparks(end));
        }
    }

    /// A server-side beam damages while it is shown: unnamed, or switched on.
    fn active_or_unnamed(&self, eng: &EngineApi<'_>, id: EdictId) -> bool {
        self.active || eng.ent(id).is_some_and(|v| v.targetname.is_empty())
    }

    /// `CLightning::DamageThink` / `BeamDamage`: what the beam touches between its ends
    /// takes `dmg` per second.
    fn damage_think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + 0.1;
        }
        let Some((start, end)) = self.beam_ends(eng, id) else {
            return;
        };
        let tr = eng.trace_line(start, end, MoveFilter::Normal, None);
        if tr.trace.fraction != 1.0
            && let Some(hit) = tr.ent
        {
            let amount = self.damage * (now - self.dmg_time) as f32;
            crate::entity::take_damage_of(g, eng, hit, Some(id), Some(id), amount, DMG_ENERGYBEAM);
        }
        self.dmg_time = now;
    }

    fn fire_beam(&self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some((origin, angles, sf)) = eng.ent(id).map(|v| (v.origin, v.angles, v.spawnflags))
        else {
            return;
        };
        let start = if !self.start_target.is_empty() {
            find_by_targetname(eng, None, &self.start_target)
                .and_then(|e| eng.ent(e).map(|v| v.origin))
                .unwrap_or(origin)
        } else {
            origin
        };
        let target_end = if !self.end_target.is_empty() {
            find_by_targetname(eng, None, &self.end_target)
                .and_then(|e| eng.ent(e).map(|v| v.origin))
        } else {
            None
        };
        let (end, laser_hit) = if let Some(pos) = target_end {
            (pos, None)
        } else if self.class == "env_laser" {
            let (fwd, _, _) = cs_pm::pm::math::angle_vectors(angles);
            let dir = if fwd.length_squared() > 0.01 {
                fwd
            } else {
                Vec3::X
            };
            let tr = eng.trace_line(start, start + dir * 4096.0, MoveFilter::Normal, Some(id));
            (tr.trace.end_pos, tr.ent)
        } else {
            (start + Vec3::X * 256.0, None)
        };
        let sprite = eng.model_index(&self.texture).unwrap_or(0);
        let life_tenths = if self.life > 0.0 {
            (self.life * 10.0).clamp(1.0, 255.0) as u8
        } else {
            10
        };
        let params = BeamParams {
            sprite,
            start_frame: 0,
            frame_rate: 10,
            life: life_tenths,
            width: self.width as u8,
            noise: self.noise,
            color: self.color,
            brightness: self.brightness,
            speed: 0,
        };
        let te = tempent::beam_points(start, end, &params);
        eng.send_temp_entity(MsgDest::Pvs(start), &te);
        if sf & SF_BEAM_SPARKSTART != 0 {
            eng.send_temp_entity(MsgDest::Pvs(start), &tempent::sparks(start));
        }
        if sf & SF_BEAM_SPARKEND != 0 {
            eng.send_temp_entity(MsgDest::Pvs(end), &tempent::sparks(end));
        }
        if self.damage > 0.0 {
            let hit =
                laser_hit.or_else(|| eng.trace_line(start, end, MoveFilter::Normal, Some(id)).ent);
            if let Some(hit) = hit {
                crate::entity::take_damage_of(
                    g,
                    eng,
                    hit,
                    Some(id),
                    Some(id),
                    self.damage,
                    dmg::GENERIC,
                );
            }
        }
    }
}

impl GameEntity for BeamEntity {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.texture = key_str(keys, "texture")
            .unwrap_or("sprites/laserbeam.spr")
            .to_string();
        precache_nonempty_model(eng, &self.texture);
        self.start_target = key_str(keys, "LightningStart").unwrap_or("").to_string();
        self.end_target = key_str(keys, "LightningEnd")
            .or_else(|| key_str(keys, "LaserTarget"))
            .unwrap_or("")
            .to_string();
        self.width = key_str(keys, "BoltWidth").map_or(0, atoi);
        self.noise = atoi(key_str(keys, "NoiseAmplitude").unwrap_or("0")).clamp(0, 255) as u8;
        self.color = key_str(keys, "rendercolor").map_or([255, 255, 255], parse_rgb);
        self.brightness = atoi(key_str(keys, "renderamt").unwrap_or("255")).clamp(0, 255) as u8;
        self.life = key_str(keys, "life").map(atof).unwrap_or(0.0);
        self.strike_time = key_str(keys, "StrikeTime")
            .map(atof)
            .unwrap_or(1.0)
            .max(0.1);
        self.damage = key_str(keys, "damage").map(atof).unwrap_or(0.0);

        let now = eng.time();
        let lightning = matches!(self.class, "env_beam" | "env_lightning");
        self.scroll = key_str(keys, "TextureScroll").map_or(0, atoi) as f32;
        self.frame_start = key_str(keys, "framestart").map_or(0, atoi) as f32;
        if lightning && key_str(keys, "texture").is_none_or(str::is_empty) {
            // `if (FStringNull(m_iszSpriteName)) { SetThink(SUB_Remove); return; }`
            return false;
        }
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        let (sf, named) = (v.spawnflags, !v.targetname.is_empty());
        self.server_side = lightning && self.life == 0.0 && sf & SF_BEAM_RING == 0;
        if self.server_side {
            // `CLightning::Spawn`, server-side branch: no strikes. A beam with a name toggles
            // (`ToggleUse`), hidden at the start unless `SF_BEAM_STARTON`; one with `dmg`
            // thinks `DamageThink`. The entity itself is made in `Activate`.
            self.dmg_time = now;
            v.nextthink = if self.damage > 0.0 { now + 0.1 } else { 0.0 };
            if named {
                if sf & SF_BEAM_STARTON == 0 {
                    v.effects = EF_NODRAW;
                    self.active = false;
                    v.nextthink = 0.0;
                } else {
                    self.active = true;
                }
            }
            self.toggle = named;
            self.start_on = sf & SF_BEAM_STARTON != 0;
            return true;
        }
        self.toggle = sf & SF_BEAM_TOGGLE != 0;
        self.start_on = sf & SF_BEAM_STARTON != 0 || !named;
        self.active = self.start_on;
        if self.active {
            v.nextthink = now + 0.1;
        }
        true
    }

    /// `CLightning::Activate`: a server-side beam becomes its beam entity.
    fn activate(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.server_side {
            self.beam_update_vars(eng, id);
        }
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        if self.server_side {
            // `CLightning::ToggleUse`: `ShouldToggle(useType, m_active)`, then hide or show the
            // beam entity, with its sparks and (for `dmg`) the damage think.
            let want = match use_type {
                UseType::On => true,
                UseType::Off => false,
                UseType::Toggle | UseType::Set => !self.active,
            };
            if want == self.active || !self.toggle {
                return;
            }
            self.active = want;
            let now = eng.time();
            if !want {
                if let Some(v) = eng.ent_mut(id) {
                    v.effects |= EF_NODRAW;
                    v.nextthink = 0.0;
                }
            } else {
                if let Some(v) = eng.ent_mut(id) {
                    v.effects &= !EF_NODRAW;
                }
                let sf = eng.ent(id).map_or(0, |v| v.spawnflags);
                if let Some((start, end)) = self.beam_ends(eng, id) {
                    self.do_sparks(eng, start, end, sf);
                }
                if self.damage > 0.0 {
                    if let Some(v) = eng.ent_mut(id) {
                        v.nextthink = now;
                    }
                    self.dmg_time = now;
                }
            }
            return;
        }
        if self.toggle || matches!(use_type, UseType::On | UseType::Off) {
            self.active = match use_type {
                UseType::On => true,
                UseType::Off => false,
                _ => !self.active,
            };
            if self.active {
                self.fire_beam(g, eng, id);
                let due = eng.time() + f64::from(self.strike_time);
                if let Some(v) = eng.ent_mut(id) {
                    v.nextthink = due;
                }
            } else {
                if let Some(v) = eng.ent_mut(id) {
                    v.nextthink = 0.0;
                }
                eng.send_temp_entity(MsgDest::All, &tempent::kill_beam(id.index));
            }
        } else {
            self.fire_beam(g, eng, id);
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.server_side {
            if self.damage > 0.0 && self.active_or_unnamed(eng, id) {
                self.damage_think(g, eng, id);
            }
            return;
        }
        if !self.active {
            return;
        }
        self.fire_beam(g, eng, id);
        let due = eng.time() + f64::from(self.strike_time);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.server_side {
            return;
        }
        self.active = self.start_on;
        let due = if self.active { eng.time() + 0.1 } else { 0.0 };
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }
}

/// What `use` does to a `CEnvSpark` (`SetUse`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SparkUse {
    /// `SetUse(NULL)`: a spark that is not a toggle cannot be used.
    #[default]
    Nothing,
    /// `SparkStart`.
    Start,
    /// `SparkStop`.
    Stop,
}

/// Repeating or triggered electrical spark emitter (`env_spark`, `CEnvSpark`, `mp.dll` Spawn
/// 0x1005cab0, SparkThink 0x1005c660, SparkStart 0x1005c5d0, DoSpark 0x1005b550). A spark with
/// `SF_SPARK_TOGGLE` (32) is switched by use and runs from the start only with
/// `SF_SPARK_STARTON` (64); any other spark runs always.
#[derive(Default, Clone)]
pub(crate) struct EnvSpark {
    /// `m_flDelay` (`MaxDelay`; 1.5 when not above 0).
    delay: f32,
    use_mode: SparkUse,
    thinking: bool,
}

pub(crate) const SPARK_SOUNDS: [&str; 6] = [
    "buttons/spark1.wav",
    "buttons/spark2.wav",
    "buttons/spark3.wav",
    "buttons/spark4.wav",
    "buttons/spark5.wav",
    "buttons/spark6.wav",
];

/// `DoSpark(pev, pev->origin)`: sparks in the middle of the box and one of six sounds at a
/// volume of `RANDOM_FLOAT(0.25, 0.75) * 0.4`.
pub(crate) fn do_spark(g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
    let Some(v) = eng.ent(id) else {
        return;
    };
    let at = v.origin + v.size * 0.5;
    eng.send_temp_entity(MsgDest::Pvs(at), &tempent::sparks(at));
    let volume = crate::bullets::random_float(g, 0.25, 0.75) * 0.4;
    let pick = (crate::bullets::random_float(g, 0.0, 1.0) * 6.0) as usize;
    if let Some(sound) = SPARK_SOUNDS.get(pick) {
        eng.emit_sound(id, CHAN_VOICE, sound, volume, ATTN_NORM, PITCH_NORM);
    }
}

impl EnvSpark {
    /// `pev->nextthink = time + 0.1 + RANDOM_FLOAT(0, m_flDelay)`.
    fn schedule(&self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let due = eng.time() + f64::from(crate::bullets::random_float(g, 0.0, self.delay)) + 0.1;
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }
}

impl GameEntity for EnvSpark {
    fn classname(&self) -> &'static str {
        "env_spark"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        for sound in SPARK_SOUNDS {
            precache_nonempty_sound(eng, sound);
        }
        self.delay = key_str(keys, "MaxDelay").map(atof).unwrap_or(0.0);
        if self.delay <= 0.0 {
            self.delay = 1.5;
        }
        let now = eng.time();
        let first = spawn_jitter(id, 1.5) + 0.1;
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        let toggle = v.spawnflags & SF_SPARK_TOGGLE != 0;
        let start_on = v.spawnflags & SF_SPARK_STARTON != 0;
        (self.thinking, self.use_mode) = match (toggle, start_on) {
            (true, true) => (true, SparkUse::Stop),
            (true, false) => (false, SparkUse::Start),
            (false, _) => (true, SparkUse::Nothing),
        };
        v.nextthink = now + first;
        true
    }

    /// `SparkStart` / `SparkStop`.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        match self.use_mode {
            SparkUse::Nothing => {}
            SparkUse::Start => {
                self.use_mode = SparkUse::Stop;
                self.thinking = true;
                self.schedule(g, eng, id);
            }
            SparkUse::Stop => {
                self.use_mode = SparkUse::Start;
                self.thinking = false;
            }
        }
    }

    /// `SparkThink`.
    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if !self.thinking {
            return;
        }
        self.schedule(g, eng, id);
        do_spark(g, eng, id);
    }
}

/// Screen shake trigger (`env_shake`, `CShake`, vtable `0x100DEAB0`).
#[derive(Default, Clone)]
pub(crate) struct EnvShake {
    amplitude: f32,
    radius: f32,
    duration: f32,
    frequency: f32,
}

impl GameEntity for EnvShake {
    fn classname(&self) -> &'static str {
        "env_shake"
    }

    /// `KeyValue` (`0x10071720`) and `Spawn` (`0x100734F0`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let num = |key: &str| key_str(keys, key).map_or(0.0, atof);
        self.amplitude = num("amplitude");
        self.radius = num("radius");
        self.duration = num("duration");
        self.frequency = num("frequency");
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects = 0;
            v.frame = 0.0;
            if v.spawnflags & SF_SHAKE_EVERYONE != 0 {
                self.radius = 0.0;
            }
        }
        true
    }

    /// `Use` (`0x10074D10`): `UTIL_ScreenShake`, for those who stand on the ground.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let origin = eng.ent(id).map_or(Vec3::ZERO, |v| v.origin);
        crate::grenade::screen_shake(
            g,
            eng,
            origin,
            self.amplitude,
            self.frequency,
            self.duration,
            self.radius,
        );
    }
}

/// Screen fade trigger (`env_fade`, `CFade`).
#[derive(Default, Clone)]
pub(crate) struct EnvFade {
    duration: f32,
    hold_time: f32,
}

impl GameEntity for EnvFade {
    fn classname(&self) -> &'static str {
        "env_fade"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.duration = key_str(keys, "duration").map_or(0.0, atof);
        self.hold_time = key_str(keys, "holdtime").map_or(0.0, atof);
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        // `CFade::Use` (`0x10074AC0`).
        let Some((sf, color, alpha)) = eng
            .ent(id)
            .map(|v| (v.spawnflags, v.rendercolor, v.renderamt))
        else {
            return;
        };
        let mut flags = 0_u16;
        if sf & SF_FADE_IN == 0 {
            flags |= 0x0001; // FFADE_OUT
        }
        if sf & SF_FADE_MODULATE != 0 {
            flags |= 0x0002;
        }
        let only = activator.and_then(|a| player_slot(g, eng, a));
        for slot in 0..g.players.len() {
            let wanted = sf & SF_FADE_ONLYONE == 0 || only == Some(slot);
            if wanted && g.players[slot].is_some() {
                let (time, hold) = (self.duration, self.hold_time);
                crate::observer::screen_fade_color(
                    eng, slot as u8, color, time, hold, alpha, flags,
                );
            }
        }
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
    }
}

/// `SF_ENVEXPLOSION_NODECAL`.
const SF_EXPL_NODECAL: u32 = 1 << 4;

/// `DECAL_SCORCH1` / `DECAL_SCORCH2` (`decals.h`): numbers in the game's decal table.
const DECAL_SCORCH1: usize = 11;
const DECAL_SCORCH2: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ExplosionThink {
    #[default]
    None,
    /// `CEnvExplosion::Smoke`.
    Smoke,
}

/// Explosion effect + radius damage trigger (`env_explosion`, `CEnvExplosion`, `mp.dll`
/// Spawn 0x10075890, Use 0x10075b90, Smoke 0x100757e0).
#[derive(Default, Clone)]
pub(crate) struct EnvExplosion {
    /// `m_iMagnitude` (`atoi` of `iMagnitude`).
    magnitude: i32,
    /// `m_spriteScale`: `max(10, (magnitude - 50) * 0.6)` as a byte.
    sprite_scale: u8,
    next: ExplosionThink,
}

/// `ExplosionCreate(center, angles, owner, magnitude, doDamage = TRUE)`: an `env_explosion` of
/// `magnitude` owned by `owner` that goes off at once (`mp.dll` 0x100756bd calls its `Use`).
pub(crate) fn explosion_create(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    center: Vec3,
    angles: Vec3,
    owner: EdictId,
    magnitude: f32,
) -> Option<EdictId> {
    let id = eng.create_entity("env_explosion")?;
    if let Some(v) = eng.ent_mut(id) {
        v.origin = center;
        v.angles = angles;
        v.owner = Some(owner);
    }
    let mut ent = EnvExplosion::default();
    let keys = [("iMagnitude".to_string(), format!("{magnitude:3}"))];
    if !ent.spawn(eng, id, &keys) {
        eng.remove_entity(id);
        return None;
    }
    ent.use_(g, eng, id, None, None, UseType::Toggle, 0.0);
    crate::entity::attach(eng, id, Box::new(ent));
    Some(id)
}

impl GameEntity for EnvExplosion {
    fn classname(&self) -> &'static str {
        "env_explosion"
    }

    /// `CEnvExplosion::KeyValue` + `Spawn`.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        precache_nonempty_model(eng, "sprites/zerogxplode.spr");
        precache_nonempty_model(eng, "sprites/steam1.spr");
        self.magnitude = key_str(keys, "iMagnitude").map(atoi).unwrap_or(0);
        self.sprite_scale = (10.0f32.max((self.magnitude - 50) as f32 * 0.6)) as u8;
        self.next = ExplosionThink::None;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.effects = EF_NODRAW;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match std::mem::take(&mut self.next) {
            ExplosionThink::None => {}
            ExplosionThink::Smoke => {
                let Some((origin, sf)) = eng.ent(id).map(|v| (v.origin, v.spawnflags)) else {
                    return;
                };
                if sf & SF_EXPL_NOSMOKE == 0 {
                    let smoke = eng.model_index("sprites/steam1.spr").unwrap_or(0);
                    eng.send_temp_entity(
                        MsgDest::Pas(origin),
                        &tempent::smoke(origin, smoke, self.sprite_scale, 12),
                    );
                }
                if sf & SF_EXPL_REPEATABLE == 0 {
                    eng.remove_entity(id);
                }
            }
        }
    }

    /// `CEnvExplosion::Use`: the blast, credited to the explosion itself (`RadiusDamage(pev,
    /// pev, magnitude, CLASS_NONE, DMG_BLAST)`), then `Smoke` 0.3 s later.
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let Some((start, sf)) = eng.ent_mut(id).map(|v| {
            v.model.clear();
            v.solid = SOLID_NOT;
            (v.origin, v.spawnflags)
        }) else {
            return;
        };
        // Pull out of the wall a bit.
        let spot = start + Vec3::new(0.0, 0.0, 8.0);
        let tr = eng.trace_line(
            spot,
            spot + Vec3::new(0.0, 0.0, -40.0),
            MoveFilter::NoMonsters,
            Some(id),
        );
        let mut origin = start;
        if tr.trace.fraction != 1.0 {
            origin = tr.trace.end_pos + tr.trace.plane_normal * (self.magnitude - 24) as f32 * 0.6;
            if let Some(v) = eng.ent_mut(id) {
                v.origin = origin;
            }
        }
        // Scorch mark.
        if sf & SF_EXPL_NODECAL == 0 {
            let number = if crate::bullets::random_float(g, 0.0, 1.0) < 0.5 {
                DECAL_SCORCH1
            } else {
                DECAL_SCORCH2
            };
            crate::bullets::decal_trace(eng, &tr, number);
        }
        // The fireball: a `NOFIREBALL` explosion still sends the message, with scale 0.
        let sprite = eng.model_index("sprites/zerogxplode.spr").unwrap_or(0);
        let scale = if sf & SF_EXPL_NOFIREBALL != 0 {
            0
        } else {
            self.sprite_scale
        };
        eng.send_temp_entity(
            MsgDest::Pas(origin),
            &tempent::explosion(origin, sprite, scale, 15, explflag::NONE),
        );
        if sf & SF_EXPL_NODAMAGE == 0 && self.magnitude > 0 {
            // `CBaseMonster::RadiusDamage` (`mp.dll` 0x1006ba70, called at 0x10075df8): it
            // reaches 3.5 times the damage.
            monster_radius_damage(
                g,
                eng,
                origin,
                id,
                Some(id),
                self.magnitude as f32,
                dmg::BLAST,
            );
        }
        self.next = ExplosionThink::Smoke;
        let now = eng.time();
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + 0.3;
        }
        if sf & SF_EXPL_NOSPARKS == 0 {
            for _ in 0..g.random_range(0, 3) {
                crate::grenade::create_spark_shower(g, eng, origin, tr.trace.plane_normal);
            }
        }
    }

    fn restart(&mut self, _g: &mut GameState, _eng: &mut EngineApi<'_>, _id: EdictId) {
        self.next = ExplosionThink::None;
    }
}

/// Entity render property mutator (`env_render`, `CRenderFxManager`).
#[derive(Default, Clone)]
pub(crate) struct EnvRender;

impl GameEntity for EnvRender {
    fn classname(&self) -> &'static str {
        "env_render"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _: &[(String, String)]) -> bool {
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let Some((target, sf)) = eng.ent(id).map(|v| (v.target.clone(), v.spawnflags)) else {
            return;
        };
        let Some((renderfx, renderamt, rendermode, rendercolor)) = eng
            .ent(id)
            .map(|v| (v.renderfx, v.renderamt, v.rendermode, v.rendercolor))
        else {
            return;
        };
        if target.is_empty() {
            return;
        }
        let mut cursor = None;
        while let Some(tid) = find_by_targetname(eng, cursor, &target) {
            cursor = Some(tid);
            if let Some(tv) = eng.ent_mut(tid) {
                if sf & SF_RENDER_MASKFX == 0 {
                    tv.renderfx = renderfx;
                }
                if sf & SF_RENDER_MASKAMT == 0 {
                    tv.renderamt = renderamt;
                }
                if sf & SF_RENDER_MASKMODE == 0 {
                    tv.rendermode = rendermode;
                }
                if sf & SF_RENDER_MASKCOLOR == 0 {
                    tv.rendercolor = rendercolor;
                }
            }
        }
    }
}

/// HUD text + optional sound trigger (`env_message`, `CMessage`).
#[derive(Default, Clone)]
pub(crate) struct EnvMessage {
    message: String,
    sound: String,
    volume: f32,
    /// `pev->speed`: the attenuation.
    attenuation: f32,
    /// The chapter title's message `CWorld::Precache` makes: its think is `SUB_CallUseToggle`.
    think_use: bool,
}

/// `CWorld::Precache`'s chapter title (mp.dll `0x100C2440`): `worldspawn` `chaptertitle` makes
/// an `env_message` with that text, `SF_MESSAGE_ONCE`, which uses itself 0.3 seconds later.
pub(crate) fn spawn_chapter_title(_g: &mut GameState, eng: &mut EngineApi<'_>, title: &str) {
    if title.is_empty() {
        return;
    }
    tracing::info!("Chapter title: {title}");
    let Some(id) = eng.create_entity("env_message") else {
        return;
    };
    let keys = vec![("message".to_string(), title.to_string())];
    let mut msg = EnvMessage {
        think_use: true,
        ..EnvMessage::default()
    };
    if !msg.spawn(eng, id, &keys) {
        eng.remove_entity(id);
        return;
    }
    let now = eng.time();
    if let Some(v) = eng.ent_mut(id) {
        v.spawnflags = SF_MESSAGE_ONCE;
        v.nextthink = now + 0.3;
    }
    crate::entity::attach(eng, id, Box::new(msg));
}

impl GameEntity for EnvMessage {
    fn classname(&self) -> &'static str {
        "env_message"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.message = key_str(keys, "message").unwrap_or("").to_string();
        self.sound = key_str(keys, "messagesound").unwrap_or("").to_string();
        // `CMessage::Spawn` (`0x10073450`).
        let volume = key_str(keys, "messagevolume").map_or(0.0, |v| atof(v) * 0.1);
        self.volume = if volume <= 0.0 { 1.0 } else { volume };
        self.attenuation = match key_str(keys, "messageattenuation").map_or(0, atoi) {
            1 => 1.25,
            2 => ATTN_NORM,
            3 => 0.0,
            _ => 2.0,
        };
        precache_nonempty_sound(eng, &self.sound);
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        // `CMessage::Use` (`0x10074C00`): without a player who asks it is for the first one.
        let sf = eng.ent(id).map_or(0, |v| v.spawnflags);
        let reader = activator.and_then(|a| player_slot(g, eng, a)).unwrap_or(0);
        for slot in 0..g.players.len() {
            let wanted = sf & SF_MESSAGE_ALL != 0 || slot == reader;
            if wanted && g.players[slot].is_some() {
                messages::hud_text(eng, MsgDest::One(slot as u8), &self.message);
            }
        }
        if !self.sound.is_empty() {
            let (volume, attn) = (self.volume, self.attenuation);
            eng.emit_sound(id, CHAN_BODY, &self.sound, volume, attn, PITCH_NORM);
        }
        if sf & SF_MESSAGE_ONCE != 0 {
            crate::entity::util_remove(eng, id);
        }
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.think_use {
            // `SUB_CallUseToggle`: `Use(this, this, USE_TOGGLE, 0)`.
            self.use_(g, eng, id, Some(id), Some(id), UseType::Toggle, 0.0);
        }
    }
}

/// Triggered blood burst emitter (`env_blood`, `CEnvBlood`).
#[derive(Default, Clone)]
pub(crate) struct EnvBlood {
    color: u8,
    amount: u8,
}

impl GameEntity for EnvBlood {
    fn classname(&self) -> &'static str {
        "env_blood"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.color = match atoi(key_str(keys, "color").unwrap_or("0")) {
            1 => 195, // yellow blood
            _ => 247, // red blood
        };
        self.amount = atoi(key_str(keys, "amount").unwrap_or("100")).clamp(1, 255) as u8;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let Some((origin, sf)) = eng.ent(id).map(|v| (v.origin, v.spawnflags)) else {
            return;
        };
        let te = if sf & SF_BLOOD_STREAM != 0 {
            tempent::blood_stream(origin, Vec3::Z, self.color, self.amount)
        } else {
            let spray = eng.model_index("sprites/bloodspray.spr").unwrap_or(0);
            let drop = eng.model_index("sprites/blood.spr").unwrap_or(0);
            tempent::blood_sprite(origin, spray, drop, self.color, (self.amount / 16).max(3))
        };
        eng.send_temp_entity(MsgDest::Pvs(origin), &te);
    }
}

/// Bubble volume emitter (`env_bubbles`, `CBubbling`): `Spawn` 0x10072c30, `KeyValue`
/// 0x10070b20, `Use` 0x10074900, `FizzThink` 0x10070860, `Precache` 0x100719d0 of retail
/// `mp.dll`. The bubbles are not a temp entity of their own: the client's `TE_FIZZ` makes them
/// rise inside the brush model named by the entity index.
#[derive(Default, Clone)]
pub(crate) struct EnvBubbles {
    /// `m_state`.
    state: bool,
    /// `m_density` (`atoi`; the message carries its low byte).
    density: i32,
    /// `m_frequency` (`atoi`).
    frequency: i32,
    /// `m_bubbleModel`.
    bubble_model: u16,
}

impl EnvBubbles {
    /// `FizzThink`'s next think delay: half a second above a frequency of 19, otherwise
    /// `2.5 - 0.1 * frequency`.
    fn fizz_delay(&self) -> f64 {
        if self.frequency > 19 {
            0.5
        } else {
            2.5 - f64::from(self.frequency) * 0.1
        }
    }
}

impl GameEntity for EnvBubbles {
    fn classname(&self) -> &'static str {
        "env_bubbles"
    }

    /// `CBubbling::Spawn`: the brush model, not solid, drawn at `renderamt` 0 with
    /// `kRenderTransTexture` (the engine skips a fully transparent model), the current's speed
    /// in `rendercolor` (the original's HACKHACK), and the first fizz two seconds in.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        // `CBubbling::KeyValue`: `density` and `frequency` are `atoi`, `current` is `pev->speed`.
        self.density = atoi(key_str(keys, "density").unwrap_or("0"));
        self.frequency = atoi(key_str(keys, "frequency").unwrap_or("0"));
        if let Some(current) = key_str(keys, "current")
            && let Some(v) = eng.ent_mut(id)
        {
            v.speed = atoi(current) as f32;
        }
        precache_nonempty_model(eng, "sprites/bubble.spr");
        self.bubble_model = eng.model_index("sprites/bubble.spr").unwrap_or(0);
        let now = eng.time();
        let model = eng.ent(id).map(|v| v.model.clone()).unwrap_or_default();
        if !model.is_empty() {
            eng.set_model(id, &model);
        }
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.renderamt = 0;
        v.rendermode = 2;
        let speed = v.speed.abs() as i32;
        v.rendercolor = [(speed >> 8) as u8, speed as u8, u8::from(v.speed < 0.0)];
        if v.spawnflags & SF_BUBBLES_STARTOFF == 0 {
            v.nextthink = now + 2.0;
            self.state = true;
        } else {
            self.state = false;
        }
        true
    }

    /// `CBubbling::Use`: `ShouldToggle` against `m_state`, then a fizz in a tenth of a second
    /// when on (a `USE_ON` on a running one included), no think when off.
    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        let toggles = match use_type {
            UseType::On => !self.state,
            UseType::Off => self.state,
            _ => true,
        };
        if toggles {
            self.state = !self.state;
        }
        let due = if self.state { eng.time() + 0.1 } else { 0.0 };
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }

    /// `CBubbling::FizzThink`: `TE_FIZZ` (entity index, bubble sprite, density) to the PAS of
    /// the brush's middle (`VecBModelOrigin`), then the next one.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if !self.state {
            return;
        }
        let Some((absmin, absmax)) = eng.ent(id).map(|v| (v.absmin, v.absmax)) else {
            return;
        };
        let origin = absmin + (absmax - absmin) * 0.5;
        let te = tempent::fizz(id.index, self.bubble_model, self.density as u8);
        eng.send_temp_entity(MsgDest::Pas(origin), &te);
        let due = eng.time() + self.fizz_delay();
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }
}

/// Particle funnel (`env_funnel`, `CEnvFunnel`).
#[derive(Default, Clone)]
pub(crate) struct EnvFunnel;

impl GameEntity for EnvFunnel {
    fn classname(&self) -> &'static str {
        "env_funnel"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        precache_nonempty_model(eng, "sprites/flare6.spr");
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
        }
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        if let Some(origin) = eng.ent(id).map(|v| v.origin) {
            let sprite = eng.model_index("sprites/flare6.spr").unwrap_or(0);
            eng.send_temp_entity(
                MsgDest::Pvs(origin),
                &tempent::sprite(origin, sprite, 10, 255),
            );
        }
    }
}

/// Map fog controller (`env_fog`, `CFog`).
#[derive(Default, Clone)]
pub(crate) struct EnvFog {
    color: [u8; 3],
    density: f32,
    enabled: bool,
}

impl GameEntity for EnvFog {
    fn classname(&self) -> &'static str {
        "env_fog"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.color = key_str(keys, "rendercolor").map_or([128, 128, 128], parse_rgb);
        self.density = key_str(keys, "density").map(atof).unwrap_or(0.001);
        self.enabled = true;
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects |= EF_NODRAW;
        }
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        _id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        self.enabled = match use_type {
            UseType::On => true,
            UseType::Off => false,
            _ => !self.enabled,
        };
        let density = if self.enabled { self.density } else { 0.0 };
        g.map_fog = if self.enabled {
            Some((self.color, self.density))
        } else {
            None
        };
        messages::fog(eng, MsgDest::All, self.color, density);
    }

    fn restart(&mut self, g: &mut GameState, _eng: &mut EngineApi<'_>, _id: EdictId) {
        self.enabled = true;
        g.map_fog = Some((self.color, self.density));
    }
}

/// Map weather marker (`env_rain`, `func_rain`, `env_snow`, `func_snow`: all four are
/// `CWeather`, vtable `0x100E9ABC`): a trigger brush (`InitTrigger`) with no touch of its own.
#[derive(Clone)]
pub(crate) struct EnvWeather {
    class: &'static str,
}

impl EnvWeather {
    pub(crate) fn new(class: &'static str) -> Self {
        Self { class }
    }
}

impl GameEntity for EnvWeather {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        crate::triggers::spawn_brush_trigger(eng, id);
        true
    }
}

/// Map light (`light`, `light_spot`, `CLight`): static unnamed lights free their edict cleanly
/// just like GoldSrc `CLight::Spawn` so large BSPs stay well within `MAX_EDICTS`; switchable
/// named lights update engine `lightstyle` entries.
#[derive(Clone)]
pub(crate) struct Light {
    class: &'static str,
    style: u8,
    pattern: String,
    start_off: bool,
    on: bool,
}

impl Light {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            style: 0,
            pattern: "m".to_string(),
            start_off: false,
            on: true,
        }
    }
}

impl GameEntity for Light {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let targetname = key_str(keys, "targetname")
            .map(str::to_string)
            .or_else(|| eng.ent(id).map(|v| v.targetname.clone()))
            .unwrap_or_default();
        if targetname.is_empty() {
            // Un-targeted static lights are pre-baked into BSP lightmaps.
            return false;
        }
        self.style = atoi(key_str(keys, "style").unwrap_or("0")).clamp(0, 63) as u8;
        self.pattern = key_str(keys, "pattern")
            .filter(|p| !p.is_empty())
            .unwrap_or("m")
            .to_string();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        v.effects |= EF_NODRAW;
        self.start_off = v.spawnflags & SF_LIGHT_START_OFF != 0;
        self.on = !self.start_off;
        if self.style >= 32 {
            eng.light_style(self.style, if self.on { &self.pattern } else { "a" });
        }
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        _id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        // `CLight::Use` (`0x10082B10`).
        if self.style >= 32 && use_type.should_toggle(self.on) {
            self.on = !self.on;
            eng.light_style(self.style, if self.on { &self.pattern } else { "a" });
        }
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, _id: EdictId) {
        self.on = !self.start_off;
        if self.style >= 32 {
            eng.light_style(self.style, if self.on { &self.pattern } else { "a" });
        }
    }
}

/// Directional sun light (`light_environment`, `CEnvLight`, `mp.dll` `KeyValue` `0x100823f0` &
/// `Spawn` `0x10082930`): populates `sv_skycolor_*` (4th `_light` brightness scalar + qrad curve)
/// and `sv_skyvec_*` from `pitch`/`angles`. Unnamed entities remove themselves on `Spawn`
/// (`0x100829f2`); named (`targetname != ""`) switchable entities survive and toggle lightstyle
/// like `CLight` (`0x10082a0f..0x10082a62`, `Restart` `0x10082830`).
#[derive(Clone)]
pub(crate) struct LightEnvironment {
    light: Light,
}

impl Default for LightEnvironment {
    fn default() -> Self {
        Self {
            light: Light::new("light_environment"),
        }
    }
}

/// `CEnvLight::KeyValue("_light")`: `sscanf("%d %d %d %d")`; one number is grey, four scale the
/// colour by `v / 255`; then "qrad direct, ambient, and gamma adjustments, as well as engine
/// scaling": `pow(c / 114, 0.6) * 264` truncated to an `int` (a value a short `sscanf` left
/// unread counts as 0).
pub(crate) fn light_environment_sky_color(raw: &str) -> [i32; 3] {
    let mut nums = [0i32; 4];
    let mut count = 0;
    for token in raw.split_whitespace().take(4) {
        let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
        if digits.is_empty() || !digits.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            break;
        }
        nums[count] = atoi(token);
        count += 1;
    }
    let [mut r, mut g, mut b, v] = nums;
    if count == 1 {
        g = r;
        b = r;
    } else if count == 4 {
        let scale = f64::from(v) / 255.0;
        r = (f64::from(r) * scale) as i32;
        g = (f64::from(g) * scale) as i32;
        b = (f64::from(b) * scale) as i32;
    }
    let adjust = |c: i32| ((f64::from(c) / 114.0).powf(0.6) * 264.0) as i32;
    [adjust(r), adjust(g), adjust(b)]
}

impl GameEntity for LightEnvironment {
    fn classname(&self) -> &'static str {
        "light_environment"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        if let Some(raw) = key_str(keys, "_light") {
            let rgb = light_environment_sky_color(raw);
            eng.set_cvar("sv_skycolor_r", &rgb[0].to_string());
            eng.set_cvar("sv_skycolor_g", &rgb[1].to_string());
            eng.set_cvar("sv_skycolor_b", &rgb[2].to_string());
        }
        // `pitch` writes `pev->angles.x` like any other key: an `angles` that comes later in the
        // map takes it back (the sun of de_aztec stands at the horizon).
        let mut angles = Vec3::ZERO;
        for (key, value) in keys {
            if key == "pitch" {
                angles.x = atof(value);
            } else {
                cs_engine::mapents::apply_angle_key(&mut angles, key, value);
            }
        }
        // `CEnvLight::Spawn` (`0x10082930`): `pev->angles.x = -pitch; UTIL_MakeVectors(pev->angles);`
        let (fwd, _, _) = cs_pm::pm::math::angle_vectors(Vec3::new(-angles.x, angles.y, 0.0));
        eng.set_cvar("sv_skyvec_x", &fwd.x.to_string());
        eng.set_cvar("sv_skyvec_y", &fwd.y.to_string());
        eng.set_cvar("sv_skyvec_z", &fwd.z.to_string());
        // `0x100829e9`: unnamed `light_environment` removes itself; named ones stay switchable
        // via `CLight::Spawn` / `Use` / `Restart`.
        self.light.spawn(eng, id, keys)
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        self.light
            .use_(g, eng, id, activator, caller, use_type, value);
    }

    fn restart(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.light.restart(g, eng, id);
    }
}

/// Soda can dispenser (`env_beverage`, `CEnvBeverage`, retail mp.dll `Spawn` 0x10072d40, `Use`
/// 0x10074980). The map's `health` is the number of cans (10 when 0), `skin` the can skin (6:
/// a random one of the first six). `frags` is the latch: a can is out until a player takes it.
#[derive(Default, Clone)]
pub(crate) struct EnvBeverage {
    initial_health: f32,
    dispensed: Vec<EdictId>,
}

impl GameEntity for EnvBeverage {
    fn classname(&self) -> &'static str {
        "env_beverage"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        // `Precache`.
        precache_nonempty_model(eng, "models/can.mdl");
        precache_nonempty_sound(eng, "weapons/g_bounce3.wav");
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if let Some(health) = key_str(keys, "health") {
            v.health = atof(health);
        }
        if let Some(skin) = key_str(keys, "skin") {
            v.skin = atoi(skin).clamp(0, i32::from(i16::MAX)) as i16;
        }
        v.solid = SOLID_NOT;
        v.effects = EF_NODRAW;
        v.frags = 0.0;
        if v.health == 0.0 {
            v.health = 10.0;
        }
        self.initial_health = v.health;
        self.dispensed.clear();
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let Some((origin, angles, skin, frags, health)) = eng
            .ent(id)
            .map(|v| (v.origin, v.angles, v.skin, v.frags, v.health))
        else {
            return;
        };
        if frags != 0.0 || health <= 0.0 {
            return;
        }
        if let Some(can) =
            crate::hl_items::create_class_entity(eng, "item_sodacan", origin, angles, Some(id))
        {
            let can_skin = if skin == 6 {
                g.random_range(0, 5) as i16
            } else {
                skin
            };
            if let Some(cv) = eng.ent_mut(can) {
                cv.skin = can_skin;
            }
            self.dispensed.push(can);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.frags = 1.0;
            v.health -= 1.0;
        }
    }

    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if let Some(v) = eng.ent_mut(id) {
            v.health = self.initial_health;
            v.frags = 0.0;
        }
        for can in self.dispensed.drain(..) {
            eng.remove_entity(can);
        }
    }
}

/// Artillery strike trigger volume (`func_mortar_field`, `CFuncMortarField`, retail mp.dll
/// `KeyValue` 0x100847c0, `Spawn` 0x10084bd0, `FieldUse` 0x10084490). Used, it plays
/// `weapons/mortar.wav` and makes `m_iCount` `monster_mortar` shells, each at the ground under
/// a random point of the field (or under the activator, or where the two controllers point)
/// spread by `m_flSpread`; the shells explode 2.5 s and later after the use. It does not fire
/// its targets. (The danger sound the first shell raises for the monsters is not made: the
/// game has no sound list for monsters.)
#[derive(Default, Clone)]
pub(crate) struct FuncMortarField {
    x_controller: String,
    y_controller: String,
    spread: f32,
    count: i32,
    control: i32,
}

impl GameEntity for FuncMortarField {
    fn classname(&self) -> &'static str {
        "func_mortar_field"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.x_controller = key_str(keys, "m_iszXController").unwrap_or("").to_string();
        self.y_controller = key_str(keys, "m_iszYController").unwrap_or("").to_string();
        self.spread = key_str(keys, "m_flSpread").map_or(0.0, atof);
        self.count = key_str(keys, "m_iCount").map_or(0, atoi);
        self.control = key_str(keys, "m_fControl").map_or(0, atoi);
        // `Precache`.
        precache_nonempty_sound(eng, "weapons/mortar.wav");
        precache_nonempty_sound(eng, "weapons/mortarhit.wav");
        precache_nonempty_model(eng, "sprites/lgtning.spr");
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects |= EF_NODRAW;
        }
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        use crate::bullets::random_float;
        let Some((mins, maxs)) = eng.ent(id).map(|v| (v.mins, v.maxs)) else {
            return;
        };
        // The point over the field the strike starts from: a random spot in the box (the box
        // of a brush entity is in world coordinates), `maxs.z` high.
        let rand_x = random_float(g, mins.x, maxs.x);
        let rand_y = random_float(g, mins.y, maxs.y);
        let size = maxs - mins;
        let (mut start_x, mut start_y) = (rand_x, rand_y);
        match self.control {
            // The strike follows the activator.
            1 => {
                if let Some(origin) = activator.and_then(|a| eng.ent(a)).map(|v| v.origin) {
                    start_x = origin.x;
                    start_y = origin.y;
                }
            }
            // Two momentary controllers pick the spot: `ideal_yaw` is their 0..1 position.
            2 => {
                let ratio = |eng: &EngineApi<'_>, name: &str| {
                    find_by_targetname(eng, None, name)
                        .and_then(|c| eng.ent(c))
                        .map(|c| c.ideal_yaw)
                };
                if let Some(r) = ratio(eng, &self.x_controller) {
                    start_x = r * size.x + mins.x;
                }
                if let Some(r) = ratio(eng, &self.y_controller) {
                    start_y = r * size.y + mins.y;
                }
            }
            _ => {}
        }
        let pitch = g.random_range(95, 124) as u8;
        eng.emit_sound(id, 2, "weapons/mortar.wav", 1.0, 0.0, pitch);
        let mut delay = 2.5_f32;
        let mut first_shell = true;
        // More than any map asks for. A damaged one asks for two thousand million.
        for _ in 0..self.count.clamp(0, 1024) {
            let sx = start_x + random_float(g, -self.spread, self.spread);
            let sy = start_y + random_float(g, -self.spread, self.spread);
            let from = Vec3::new(sx, sy, maxs.z);
            let tr = eng.trace_line(
                from,
                from - Vec3::new(0.0, 0.0, 4096.0),
                MoveFilter::NoMonsters,
                Some(id),
            );
            if let Some(shell) = crate::hl_items::create_class_entity(
                eng,
                "monster_mortar",
                tr.trace.end_pos,
                Vec3::ZERO,
                activator,
            ) {
                let due = eng.time() + f64::from(delay);
                if let Some(v) = eng.ent_mut(shell) {
                    v.nextthink = due;
                }
            }
            // The first shell warns of where it will land (`bits_SOUND_DANGER`, 400, 0.3 s).
            if first_shell {
                first_shell = false;
                let now = eng.time();
                insert_sound(g, now, BITS_SOUND_DANGER, tr.trace.end_pos, 400, 0.3);
            }
            delay += random_float(g, 0.2, 0.5);
        }
    }
}

/// `rgdpvpreset` (mp.dll `0x100FA388`): the dynamic pitch and volume presets 1 to 27, as
/// `pitch`, `pitchstart`, `spinup`, `spindown`, `volrun`, `volstart`, `fadein`, `fadeout`,
/// `lfotype`, `lforate`, `lfomodpitch`, `lfomodvol`, `cspinup`.
#[rustfmt::skip]
const AMBIENT_PRESETS: [[i32; 13]; 27] = [
    [255, 75, 95, 95, 10, 1, 50, 95, 0, 0, 0, 0, 0],
    [255, 85, 70, 88, 10, 1, 20, 88, 0, 0, 0, 0, 0],
    [255, 100, 50, 75, 10, 1, 10, 75, 0, 0, 0, 0, 0],
    [100, 100, 0, 0, 10, 1, 90, 90, 0, 0, 0, 0, 0],
    [100, 100, 0, 0, 10, 1, 80, 80, 0, 0, 0, 0, 0],
    [100, 100, 0, 0, 10, 1, 50, 70, 0, 0, 0, 0, 0],
    [100, 100, 0, 0, 5, 1, 40, 50, 1, 50, 0, 10, 0],
    [100, 100, 0, 0, 5, 1, 40, 50, 1, 150, 0, 10, 0],
    [100, 100, 0, 0, 5, 1, 40, 50, 1, 750, 0, 10, 0],
    [128, 100, 50, 75, 10, 1, 30, 40, 2, 8, 20, 0, 0],
    [128, 100, 50, 75, 10, 1, 30, 40, 2, 25, 20, 0, 0],
    [128, 100, 50, 75, 10, 1, 30, 40, 2, 70, 20, 0, 0],
    [50, 50, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [70, 70, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [90, 90, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [120, 120, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [180, 180, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [255, 255, 0, 0, 10, 1, 20, 50, 0, 0, 0, 0, 0],
    [200, 75, 90, 90, 10, 1, 50, 90, 2, 100, 20, 0, 0],
    [255, 75, 97, 90, 10, 1, 50, 90, 1, 40, 50, 0, 0],
    [100, 100, 0, 0, 10, 1, 30, 50, 3, 15, 20, 0, 0],
    [160, 160, 0, 0, 10, 1, 50, 50, 3, 500, 25, 0, 0],
    [255, 75, 88, 0, 10, 1, 40, 0, 0, 0, 0, 0, 5],
    [200, 20, 95, 70, 10, 1, 70, 70, 3, 20, 50, 0, 0],
    [180, 100, 50, 60, 10, 1, 40, 60, 2, 90, 100, 100, 0],
    [60, 60, 0, 0, 10, 1, 40, 70, 3, 80, 20, 50, 0],
    [128, 90, 10, 10, 10, 1, 20, 40, 1, 5, 10, 20, 0],
];

/// `dynpitchvol_t`: the running state of an `ambient_generic`. Volumes are percent, pitches 100
/// for normal; a `frac` is the value times 256, and a ramp is what it moves by each think.
#[derive(Debug, Clone, Default)]
struct DynPitchVol {
    preset: i32,
    pitch_run: i32,
    pitch_start: i32,
    spin_up: i32,
    spin_down: i32,
    vol_run: i32,
    vol_start: i32,
    fade_in: i32,
    fade_out: i32,
    /// 1 square, 2 triangle, 3 random.
    lfo_type: i32,
    lfo_rate: i32,
    lfo_mod_pitch: i32,
    lfo_mod_vol: i32,
    /// How many uses speed it up before it stays as it is.
    c_spin_up: i32,
    c_spin_count: i32,
    pitch: i32,
    spin_up_sav: i32,
    spin_down_sav: i32,
    pitch_frac: i32,
    vol: i32,
    fade_in_sav: i32,
    fade_out_sav: i32,
    vol_frac: i32,
    lfo_frac: i32,
    lfo_mult: i32,
}

/// The ramp of a `spinup`, `spindown`, `fadein` or `fadeout` of 1 to 100 (100 is the slowest).
fn ambient_ramp(value: i32) -> i32 {
    if value > 0 { (101 - value) << 6 } else { value }
}

impl DynPitchVol {
    /// `CAmbientGeneric::KeyValue` (mp.dll `0x100AC730`), in the order of the map.
    fn key_value(&mut self, key: &str, value: &str) {
        let n = atoi(value);
        let ramp = ambient_ramp(n.clamp(0, 100));
        match key {
            "preset" => self.preset = n,
            "pitch" => self.pitch_run = n.clamp(0, 255),
            "pitchstart" => self.pitch_start = n.clamp(0, 255),
            "spinup" => (self.spin_up, self.spin_up_sav) = (ramp, ramp),
            "spindown" => (self.spin_down, self.spin_down_sav) = (ramp, ramp),
            "volstart" => self.vol_start = n.clamp(0, 10) * 10,
            "fadein" => (self.fade_in, self.fade_in_sav) = (ramp, ramp),
            "fadeout" => (self.fade_out, self.fade_out_sav) = (ramp, ramp),
            "lfotype" => self.lfo_type = if n > 4 { 2 } else { n },
            "lforate" => self.lfo_rate = n.clamp(0, 1000) << 8,
            "lfomodpitch" => self.lfo_mod_pitch = n.clamp(0, 100),
            "lfomodvol" => self.lfo_mod_vol = n.clamp(0, 100),
            "cspinup" => self.c_spin_up = n.clamp(0, 100),
            _ => {}
        }
    }

    /// `InitModulationParms` (`0x100AC500`): the state at the start of the sound. `health` is
    /// the volume, 0 to 10.
    fn init(&mut self, health: f32) {
        self.vol_run = ((health * 10.0) as i32).clamp(0, 100);
        let row = usize::try_from(self.preset - 1)
            .ok()
            .and_then(|i| AMBIENT_PRESETS.get(i));
        if let Some(p) = row {
            *self = Self {
                preset: self.preset,
                pitch_run: p[0],
                pitch_start: p[1],
                spin_up: p[2],
                spin_down: p[3],
                vol_run: p[4] * 10,
                vol_start: p[5] * 10,
                fade_in: p[6],
                fade_out: p[7],
                lfo_type: p[8],
                lfo_rate: p[9] << 8,
                lfo_mod_pitch: p[10],
                lfo_mod_vol: p[11],
                c_spin_up: p[12],
                spin_up_sav: ambient_ramp(p[2]),
                spin_down_sav: ambient_ramp(p[3]),
                fade_in_sav: ambient_ramp(p[6]),
                fade_out_sav: ambient_ramp(p[7]),
                ..Self::default()
            };
        }
        self.fade_in = self.fade_in_sav;
        self.fade_out = 0;
        self.vol = if self.fade_in != 0 {
            self.vol_start
        } else {
            self.vol_run
        };
        self.spin_up = self.spin_up_sav;
        self.spin_down = 0;
        self.pitch = if self.spin_up != 0 {
            self.pitch_start
        } else {
            self.pitch_run
        };
        if self.pitch == 0 {
            self.pitch = 100;
        }
        self.pitch_frac = self.pitch << 8;
        self.vol_frac = self.vol << 8;
        self.lfo_frac = 0;
        self.lfo_rate = self.lfo_rate.abs();
        self.c_spin_count = 1;
        if self.c_spin_up != 0 {
            let step = (255 - self.pitch_start) / self.c_spin_up;
            self.pitch_run = (self.pitch_start + step).min(255);
        }
        // Pitch 100 cannot be changed while it plays, so a sound that will change starts at 101.
        if (self.spin_up != 0
            || self.spin_down_sav != 0
            || (self.lfo_type != 0 && self.lfo_mod_pitch != 0))
            && self.pitch == 100
        {
            self.pitch = 101;
        }
    }
}

/// Ambient map sound emitter (`ambient_generic`, `CAmbientGeneric`, mp.dll vtable `0x100E6A24`).
#[derive(Default, Clone)]
pub(crate) struct AmbientGeneric {
    /// `pev->message`.
    sample: String,
    dpv: DynPitchVol,
    attenuation: f32,
    /// `m_fActive`, `m_fLooping`.
    active: bool,
    looping: bool,
}

impl AmbientGeneric {
    /// `UTIL_EmitAmbientSound` (`0x100B81B0`) at its origin, `volume` in percent.
    fn emit(
        &self,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        volume: i32,
        attenuation: f32,
        flags: u32,
        pitch: i32,
    ) {
        let origin = eng.ent(id).map_or(Vec3::ZERO, |v| v.origin);
        let volume = (f64::from(volume) * 0.01) as f32;
        eng.emit_ambient_sound(
            id,
            origin,
            &self.sample,
            volume,
            attenuation,
            flags as i32,
            pitch,
        );
    }

    /// `UTIL_EmitAmbientSound(..., 0, 0, SND_STOP, 0)`.
    fn stop(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        self.emit(eng, id, 0, 0.0, SND_FL_STOP, 0);
    }

    fn play(&self, eng: &mut EngineApi<'_>, id: EdictId, flags: u32) {
        self.emit(
            eng,
            id,
            self.dpv.vol,
            self.attenuation,
            flags,
            self.dpv.pitch,
        );
    }

    fn init_modulation(&mut self, eng: &EngineApi<'_>, id: EdictId) {
        self.dpv.init(eng.ent(id).map_or(0.0, |v| v.health));
    }

    /// `pev->nextthink = gpGlobals->time + delay`.
    fn think_in(eng: &mut EngineApi<'_>, id: EdictId, delay: f32) {
        let next = f64::from(eng.time() as f32 + delay);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = next;
        }
    }
}

impl GameEntity for AmbientGeneric {
    fn classname(&self) -> &'static str {
        "ambient_generic"
    }

    /// `KeyValue`, `Spawn` (`0x100ADDA0`) and `Precache` (`0x100ACDB0`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        for (key, value) in keys {
            match key.as_str() {
                "message" => self.sample.clone_from(value),
                "health" => {
                    if let Some(v) = eng.ent_mut(id) {
                        v.health = atof(value);
                    }
                }
                _ => self.dpv.key_value(key, value),
            }
        }
        // "EMPTY AMBIENT AT": the original removes it 0.1 s later, and it does nothing until then.
        if self.sample.is_empty() {
            return false;
        }
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        let sf = v.spawnflags;
        // Everywhere 0, small radius (2) 2.0 (`ATTN_IDLE`), medium (4) and the default 1.25
        // (`ATTN_STATIC`), large (8) 0.8.
        self.attenuation = if sf & 1 != 0 {
            0.0
        } else if sf & 2 != 0 {
            2.0
        } else if sf & 4 != 0 || sf & 8 == 0 {
            1.25
        } else {
            0.8
        };
        self.looping = sf & SF_AMBIENT_NOT_LOOPING == 0;
        if self.sample.len() > 1 && !self.sample.starts_with('!') {
            precache_nonempty_sound(eng, &self.sample);
        }
        self.init_modulation(eng, id);
        self.active = sf & SF_AMBIENT_START_SILENT == 0 && self.looping;
        if self.active {
            self.play(eng, id, cs_proto48::messages::SND_FL_SPAWNING);
            Self::think_in(eng, id, 0.1);
        }
        true
    }

    /// `ToggleUse` (`0x100AED00`).
    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        match use_type {
            UseType::On if self.active => return,
            UseType::Off if !self.active => return,
            // "Momentary buttons will pass down a float in here."
            UseType::Set if self.active => {
                let value = value.min(1.0);
                let value = if value < 0.0 { 0.01 } else { value };
                self.dpv.pitch = (value * 255.0) as i32;
                self.emit(eng, id, 0, 0.0, SND_FL_CHANGE_PITCH, self.dpv.pitch);
                return;
            }
            _ => {}
        }
        if !self.active {
            if self.looping {
                self.active = true;
            } else {
                // "shut sound off now - may be interrupting a long non-looping sound"
                self.stop(eng, id);
            }
            self.init_modulation(eng, id);
            self.play(eng, id, 0);
            Self::think_in(eng, id, 0.1);
            return;
        }
        let dpv = &mut self.dpv;
        if dpv.c_spin_up != 0 {
            // Each use speeds it up, until it has had `cspinup` of them; it never stops.
            if dpv.c_spin_count <= dpv.c_spin_up {
                dpv.c_spin_count += 1;
                let step = (255 - dpv.pitch_start) / dpv.c_spin_up;
                dpv.spin_up = dpv.spin_up_sav;
                dpv.spin_down = 0;
                dpv.pitch_run = (dpv.pitch_start + dpv.c_spin_count * step).min(255);
                Self::think_in(eng, id, 0.1);
            }
            return;
        }
        self.active = false;
        // "HACKHACK - this makes the code in Precache() work properly after a save/restore".
        if let Some(v) = eng.ent_mut(id) {
            v.spawnflags |= SF_AMBIENT_START_SILENT;
        }
        if dpv.spin_down_sav != 0 || dpv.fade_out_sav != 0 {
            dpv.spin_down = dpv.spin_down_sav;
            dpv.fade_out = dpv.fade_out_sav;
            dpv.spin_up = 0;
            dpv.fade_in = 0;
            Self::think_in(eng, id, 0.1);
        } else {
            self.stop(eng, id);
        }
    }

    /// `RampThink` (`0x100ACEF0`): every 0.2 s while something is ramping or an LFO is set.
    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let dpv = &mut self.dpv;
        let (mut pitch, mut vol) = (dpv.pitch, dpv.vol);
        let mut flags = 0;
        let mut changed = false;
        let spinning = dpv.spin_up != 0 || dpv.spin_down != 0;
        let fading = dpv.fade_in != 0 || dpv.fade_out != 0;
        if !spinning && !fading && dpv.lfo_type == 0 {
            return;
        }
        if spinning {
            let before = dpv.pitch_frac >> 8;
            if dpv.spin_up > 0 {
                dpv.pitch_frac += dpv.spin_up;
            } else if dpv.spin_down > 0 {
                dpv.pitch_frac -= dpv.spin_down;
            }
            pitch = dpv.pitch_frac >> 8;
            if pitch > dpv.pitch_run {
                pitch = dpv.pitch_run;
                dpv.spin_up = 0;
            }
            if pitch < dpv.pitch_start {
                dpv.spin_down = 0;
                self.stop(eng, id);
                return;
            }
            pitch = pitch.clamp(1, 255);
            dpv.pitch = pitch;
            changed |= before != pitch;
            flags |= SND_FL_CHANGE_PITCH;
        }
        if fading {
            let before = dpv.vol_frac >> 8;
            if dpv.fade_in > 0 {
                dpv.vol_frac += dpv.fade_in;
            } else if dpv.fade_out > 0 {
                dpv.vol_frac -= dpv.fade_out;
            }
            vol = dpv.vol_frac >> 8;
            if vol > dpv.vol_run {
                vol = dpv.vol_run;
                dpv.fade_in = 0;
            }
            if vol < dpv.vol_start {
                dpv.fade_out = 0;
                self.stop(eng, id);
                return;
            }
            vol = vol.clamp(1, 100);
            dpv.vol = vol;
            changed |= before != vol;
            flags |= SND_FL_CHANGE_VOL;
        }
        if dpv.lfo_type != 0 {
            if dpv.lfo_frac > 0x6fff_ffff {
                dpv.lfo_frac = 0;
            }
            dpv.lfo_frac += dpv.lfo_rate;
            let mut pos = dpv.lfo_frac >> 8;
            if dpv.lfo_frac < 0 {
                dpv.lfo_frac = 0;
                dpv.lfo_rate = dpv.lfo_rate.abs();
                pos = 0;
            } else if pos > 255 {
                dpv.lfo_frac = 255 << 8;
                dpv.lfo_rate = -dpv.lfo_rate.abs();
                pos = 255;
            }
            match dpv.lfo_type {
                1 => dpv.lfo_mult = if pos < 128 { 255 } else { 0 },
                3 => {
                    if pos == 255 {
                        dpv.lfo_mult = g.random_range(0, 255);
                    }
                }
                _ => dpv.lfo_mult = pos,
            }
            if dpv.lfo_mod_pitch != 0 {
                let before = pitch;
                pitch = (pitch + (dpv.lfo_mult - 128) * dpv.lfo_mod_pitch / 100).clamp(1, 255);
                changed |= before != pitch;
                flags |= SND_FL_CHANGE_PITCH;
            }
            if dpv.lfo_mod_vol != 0 {
                let before = vol;
                vol = (vol + (dpv.lfo_mult - 128) * dpv.lfo_mod_vol / 100).clamp(0, 100);
                changed |= before != vol;
                flags |= SND_FL_CHANGE_VOL;
            }
        }
        if flags != 0 && changed {
            // `PITCH_NORM` would be taken for "no change".
            let pitch = if pitch == 100 { 101 } else { pitch };
            self.emit(eng, id, vol, self.attenuation, flags, pitch);
        }
        Self::think_in(eng, id, 0.2);
    }

    /// `Restart` (`0x100AD320`): the sound is stopped, and starts from the beginning unless it is
    /// `NOT_LOOPING`; one that started silent plays from then on.
    fn restart(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.stop(eng, id);
        self.init_modulation(eng, id);
        Self::think_in(eng, id, 0.1);
        let Some(sf) = eng.ent(id).map(|v| v.spawnflags) else {
            return;
        };
        self.looping = sf & SF_AMBIENT_NOT_LOOPING == 0;
        self.active = self.looping;
        if self.looping {
            self.play(eng, id, 0);
        }
    }
}

/// A stand-in for `RANDOM_FLOAT(0, max)` at spawn time, where the game has no generator at hand:
/// a fixed spread over the edict number (what matters is that neighbours do not think together).
pub(crate) fn spawn_jitter(id: EdictId, max: f32) -> f64 {
    let h = u32::from(id.index).wrapping_mul(2_654_435_761) >> 8;
    f64::from(max) * f64::from(h & 0xFFFF) / 65536.0
}

/// `PF_newcheckclient` (ReHLDS `pr_cmds.cpp`): the next client after edict `check` that is in
/// the game, alive and targetable (the same one again when there is no other).
fn new_check_client(g: &GameState, eng: &EngineApi<'_>, check: usize) -> usize {
    let max = usize::from(eng.max_clients());
    let check = check.clamp(1, max);
    let mut i = if check == max { 1 } else { check + 1 };
    loop {
        if i == max + 1 {
            i = 1;
        }
        if i == check {
            return i;
        }
        let slot = i - 1;
        let alive = g.players.get(slot).is_some_and(Option::is_some)
            && eng
                .ent(eng.client_edict(slot as u8))
                .is_some_and(|v| v.health > 0.0 && v.flags & cs_engine::consts::FL_NOTARGET == 0);
        if alive {
            return i;
        }
        i += 1;
    }
}

/// `FIND_CLIENT_IN_PVS(edict)` (`PF_FindClientInPvs`): every 0.1 s of server time the engine
/// moves on to the next client; that client is returned when it is alive and its eyes are in the
/// potentially visible set of `id`'s.
pub(crate) fn find_client_in_pvs(
    g: &mut GameState,
    eng: &EngineApi<'_>,
    id: EdictId,
) -> Option<usize> {
    let now = eng.time();
    if now - g.client_check.1 >= 0.1 {
        g.client_check.0 = new_check_client(g, eng, g.client_check.0);
        g.client_check.1 = now;
    }
    let slot = g.client_check.0.checked_sub(1)?;
    g.players.get(slot)?.as_ref()?;
    let client = eng.ent(eng.client_edict(slot as u8))?;
    if client.health <= 0.0 {
        return None;
    }
    let me = eng.ent(id)?;
    eng.point_in_pvs_of(me.origin + me.view_ofs, client.origin + client.view_ofs)
        .then_some(slot)
}

/// Per-player room sound zone (`env_sound`, `CEnvSound`, `mp.dll` Think 0x100aeac0,
/// `FEnvSoundInRange` 0x100ac370): in a `radius` with a clear line of sight the player's DSP
/// room type becomes `roomtype`; the nearest zone wins per player.
#[derive(Clone)]
pub(crate) struct EnvSound {
    radius: f32,
    room_type: f32,
}

impl Default for EnvSound {
    fn default() -> Self {
        Self {
            radius: 0.0,
            room_type: 0.0,
        }
    }
}

impl EnvSound {
    /// `FEnvSoundInRange(pev, pevTarget, &range)`: the range when the line of sight from this
    /// zone to the target's eyes is free and no longer than the radius.
    fn in_range(&self, eng: &EngineApi<'_>, id: EdictId, target: EdictId) -> Option<f32> {
        let me = eng.ent(id)?;
        let spot1 = me.origin + me.view_ofs;
        let t = eng.ent(target)?;
        let spot2 = t.origin + t.view_ofs;
        let tr = eng.trace_line(spot1, spot2, MoveFilter::NoMonsters, None);
        // "check if line of sight crosses water boundary, or is blocked"
        if eng.line_crosses_open_and_water(spot1, spot2) || tr.trace.fraction != 1.0 {
            return None;
        }
        let range = (tr.trace.end_pos - spot1).length();
        (range <= self.radius).then_some(range)
    }
}

impl GameEntity for EnvSound {
    fn classname(&self) -> &'static str {
        "env_sound"
    }

    /// `CEnvSound::KeyValue` (`radius`, `roomtype`, both `atof`) and `Spawn`: the first think
    /// comes after `RANDOM_FLOAT(0, 0.5)`.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.radius = key_str(keys, "radius").map(atof).unwrap_or(0.0);
        self.room_type = key_str(keys, "roomtype").map(atof).unwrap_or(0.0);
        let now = eng.time();
        let delay = spawn_jitter(id, 0.5);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + delay;
        }
        true
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        let next = self.think_player(g, eng, id);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + next;
        }
    }
}

impl EnvSound {
    /// The body of `CEnvSound::Think`; returns the delay to the next think: 0.25 s while a
    /// client is near, 0.75 s when none is in the PVS or the current one left the range.
    fn think_player(&self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) -> f64 {
        // "no player in pvs of sound entity, slow it down"
        let Some(slot) = find_client_in_pvs(g, eng, id) else {
            return 0.75;
        };
        let player_ent = eng.client_edict(slot as u8);
        let (last, roomtype, range) = {
            let Some(p) = g.players[slot].as_ref() else {
                return 0.75;
            };
            (p.snd_last, p.snd_roomtype, p.snd_range)
        };
        // Is this the sound entity currently affecting the player?
        let last_is_valid = last.is_some_and(|l| eng.ent(l).is_some());
        if last_is_valid && last == Some(id) {
            if roomtype != 0.0 && range != 0.0 {
                // "we're looking at a valid sound entity affecting player, check to make sure
                // it's still valid"
                match self.in_range(eng, id, player_ent) {
                    Some(new_range) => {
                        if let Some(p) = g.players[slot].as_mut() {
                            p.snd_range = new_range;
                        }
                        return 0.25;
                    }
                    None => {
                        if let Some(p) = g.players[slot].as_mut() {
                            p.snd_range = 0.0;
                            p.snd_roomtype = 0.0;
                        }
                    }
                }
            }
            return 0.75;
        }
        // Not the current one: take over when it is closer, or nothing sets the room.
        if let Some(new_range) = self.in_range(eng, id, player_ent)
            && (range > new_range || range == 0.0)
        {
            if let Some(p) = g.players[slot].as_mut() {
                p.snd_last = Some(id);
                p.snd_roomtype = self.room_type;
                p.snd_range = new_range;
            }
            let [lo, hi] = (self.room_type as i32 as i16 as u16).to_le_bytes();
            eng.send_engine_message(MsgDest::One(slot as u8), svc::ROOMTYPE, &[lo, hi]);
        }
        0.25
    }
}

/// A loudspeaker that says something now and then (`speaker`, `CSpeaker`): one of a group of
/// sentences, or one sentence once.
#[derive(Default, Clone)]
pub(crate) struct Speaker {
    /// The group (`preset` or `message`) or the sentence `!NAME`.
    message: String,
    /// The first time is still to be drawn, which needs the game's random numbers.
    waking: bool,
}

/// The groups the numbers of `preset` mean, from 1 on.
const SPEAKER_PRESETS: [&str; 12] = [
    "C1A0_", "C1A1_", "C1A2_", "C1A3_", "C1A4_", "C2A1_", "C2A2_", "C2A3_", "C2A4_", "C2A5_",
    "C3A1_", "C3A2_",
];

impl GameEntity for Speaker {
    fn classname(&self) -> &'static str {
        "speaker"
    }

    /// `KeyValue` (`0x100ACD40`), `Spawn` (`0x100ADF30`) and `Precache` (`0x100ACEA0`): the first
    /// time is 5 to 15 s after the start.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.message = key_str(keys, "message").unwrap_or("").to_string();
        let preset = key_str(keys, "preset").map_or(0, atoi);
        if preset != 0 {
            // A number that is not in the list says nothing.
            let group = usize::try_from(preset)
                .ok()
                .and_then(|n| SPEAKER_PRESETS.get(n.wrapping_sub(1)));
            self.message = group.copied().unwrap_or("").to_string();
        } else if self.message.is_empty() {
            return false;
        }
        let now = eng.time();
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = SOLID_NOT;
        v.movetype = MOVETYPE_NONE;
        if let Some(health) = key_str(keys, "health") {
            v.health = atof(health);
        }
        if v.spawnflags & SF_SPEAKER_START_SILENT == 0 {
            v.nextthink = now + 5.0;
            self.waking = true;
        }
        true
    }

    /// `ToggleUse` (`0x100AEFA0`): it is on while it has something to say later.
    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        let on = eng.ent(id).is_some_and(|v| v.nextthink > 0.0);
        let turn_on = match use_type {
            UseType::On if on => return,
            UseType::Off if !on => return,
            _ => !on,
        };
        self.waking = false;
        let due = if turn_on { eng.time() + 0.1 } else { 0.0 };
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }

    /// `SpeakerThink` (`0x100AE020`).
    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        let later =
            |g: &mut GameState, low, high| f64::from(crate::bullets::random_float(g, low, high));
        let due = if std::mem::take(&mut self.waking) {
            now + later(g, 0.0, 10.0)
        } else if now <= g.sentences.talk_wait {
            // Another one talks.
            g.sentences.talk_wait + later(g, 5.0, 10.0)
        } else {
            let volume = eng.ent(id).map_or(0.0, |v| v.health) * 0.1;
            if self.message.starts_with('!') {
                let origin = eng.ent(id).map_or(Vec3::ZERO, |v| v.origin);
                if let Some(sample) = g.sentences.sample(&self.message) {
                    eng.emit_ambient_sound(id, origin, &sample, volume, 0.3, 0, 100);
                }
                0.0
            } else {
                if !crate::sentences::play_random(g, eng, id, &self.message, volume, 0.3) {
                    tracing::debug!(group = self.message, "speaker with an unknown group");
                }
                g.sentences.talk_wait = now + 5.0;
                now + later(g, 15.0, 135.0)
            }
        };
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }
}

/// `bits_SOUND_DANGER` (`soundent.h`): something that will hurt is about to land there.
pub(crate) const BITS_SOUND_DANGER: i32 = 1 << 5;
/// `CSoundEnt::MAX_WORLD_SOUNDS`-sized pool of live sounds.
const MAX_WORLD_SOUNDS: usize = 64;

/// `CSoundEnt::InsertSound(iType, vecOrigin, iVolume, flDuration)`: a sound the world lists until
/// `duration` seconds have passed (a full pool drops it, as the original's empty free list does).
pub(crate) fn insert_sound(
    g: &mut GameState,
    now: f64,
    kind: i32,
    origin: Vec3,
    volume: i32,
    duration: f32,
) {
    if g.world_sounds.len() >= MAX_WORLD_SOUNDS {
        return;
    }
    g.world_sounds
        .push((origin, kind, now + f64::from(duration), volume));
}

/// World sound queue manager (`soundent`, `CSoundEnt`).
#[derive(Clone)]
pub(crate) struct SoundEnt;

impl GameEntity for SoundEnt {
    fn classname(&self) -> &'static str {
        "soundent"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let now = eng.time();
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects |= EF_NODRAW;
            v.nextthink = now + 0.3;
        }
        true
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let now = eng.time();
        g.world_sounds.retain(|&(_, _, expiry, _)| expiry > now);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = now + 0.3;
        }
    }

    fn restart(&mut self, g: &mut GameState, _eng: &mut EngineApi<'_>, _id: EdictId) {
        g.world_sounds.clear();
    }
}
