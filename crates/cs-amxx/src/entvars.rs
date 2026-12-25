//! The fields of an entity (`entvars_t`) as `pev` and `entity_get_*` number them.

use std::collections::HashMap;
use std::sync::OnceLock;

use cs_engine::consts::FL_GODMODE;
use cs_engine::{EdictId, EngineApi, EntVars};
use glam::Vec3;

use crate::entities::{SharedEntityMemory, lock};
use crate::natives::{AmxxCsHooks, AmxxNativeDispatch, read_amx_vec3, write_amx_vec3};
use crate::natives_modules::{csw_to_weapon_name, decode_weapon_ent};
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Var {
    Classname,
    Globalname,
    Model,
    Target,
    Targetname,
    Netname,
    Message,
    Noise,
    Noise1,
    Noise2,
    Noise3,
    Chain,
    DmgInflictor,
    Enemy,
    Aiment,
    Owner,
    Groundentity,
    Euser1,
    Euser2,
    Euser3,
    Euser4,
    Impacttime,
    Starttime,
    Idealpitch,
    IdealYaw,
    PitchSpeed,
    YawSpeed,
    Ltime,
    Nextthink,
    Gravity,
    Friction,
    Frame,
    Animtime,
    Framerate,
    Scale,
    Renderamt,
    Health,
    Frags,
    Takedamage,
    MaxHealth,
    TeleportTime,
    Armortype,
    Armorvalue,
    DmgTake,
    DmgSave,
    Dmg,
    Dmgtime,
    Speed,
    AirFinished,
    PainFinished,
    RadsuitFinished,
    Maxspeed,
    Fov,
    FlFallVelocity,
    Fuser1,
    Fuser2,
    Fuser3,
    Fuser4,
    Fixangle,
    Modelindex,
    Viewmodel,
    Weaponmodel,
    Movetype,
    Solid,
    Skin,
    Body,
    Effects,
    LightLevel,
    Sequence,
    Gaitsequence,
    Rendermode,
    Renderfx,
    Weapons,
    Deadflag,
    Button,
    Impulse,
    Spawnflags,
    Flags,
    Colormap,
    Team,
    Waterlevel,
    Watertype,
    Playerclass,
    Weaponanim,
    Pushmsec,
    BInDuck,
    FlTimeStepSound,
    FlSwimTime,
    FlDuckTime,
    IStepLeft,
    Gamestate,
    Oldbuttons,
    Groupinfo,
    Iuser1,
    Iuser2,
    Iuser3,
    Iuser4,
    Controller0,
    Controller1,
    Controller2,
    Controller3,
    Blending0,
    Blending1,
    Controller,
    Blending,
    Origin,
    Oldorigin,
    Velocity,
    Basevelocity,
    Clbasevelocity,
    Movedir,
    Angles,
    Avelocity,
    VAngle,
    Endpos,
    Startpos,
    Absmin,
    Absmax,
    Mins,
    Maxs,
    Size,
    Rendercolor,
    ViewOfs,
    Vuser1,
    Vuser2,
    Vuser3,
    Vuser4,
    Punchangle,
    Weaponmodel2,
    Viewmodel2,
    ContainingEntity,
}

use Var::*;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i32),
    Float(f32),
    Vector(Vec3),
    Byte(u8),
    Bytes(Vec<u8>),
    Edict(Option<EdictId>),
    Text(String),
}

/// The `pev_*` constants: each block starts behind its `pev_*_start`.
const PEV: &[(i32, &[Var])] = &[
    (1, TEXTS),
    (14, EDICTS),
    (26, FLOATS),
    (65, INTS),
    (106, BYTES),
    (114, ARRAYS),
    (118, VECTORS),
    (143, TEXTS2),
    (147, EDICTS2),
];

const TEXTS: &[Var] = &[
    Classname, Globalname, Model, Target, Targetname, Netname, Message, Noise, Noise1, Noise2,
    Noise3,
];

const EDICTS: &[Var] = &[
    Chain,
    DmgInflictor,
    Enemy,
    Aiment,
    Owner,
    Groundentity,
    Euser1,
    Euser2,
    Euser3,
    Euser4,
];

const FLOATS: &[Var] = &[
    Impacttime,
    Starttime,
    Idealpitch,
    IdealYaw,
    PitchSpeed,
    YawSpeed,
    Ltime,
    Nextthink,
    Gravity,
    Friction,
    Frame,
    Animtime,
    Framerate,
    Scale,
    Renderamt,
    Health,
    Frags,
    Takedamage,
    MaxHealth,
    TeleportTime,
    Armortype,
    Armorvalue,
    DmgTake,
    DmgSave,
    Dmg,
    Dmgtime,
    Speed,
    AirFinished,
    PainFinished,
    RadsuitFinished,
    Maxspeed,
    Fov,
    FlFallVelocity,
    Fuser1,
    Fuser2,
    Fuser3,
    Fuser4,
];

const INTS: &[Var] = &[
    Fixangle,
    Modelindex,
    Viewmodel,
    Weaponmodel,
    Movetype,
    Solid,
    Skin,
    Body,
    Effects,
    LightLevel,
    Sequence,
    Gaitsequence,
    Rendermode,
    Renderfx,
    Weapons,
    Deadflag,
    Button,
    Impulse,
    Spawnflags,
    Flags,
    Colormap,
    Team,
    Waterlevel,
    Watertype,
    Playerclass,
    Weaponanim,
    Pushmsec,
    BInDuck,
    FlTimeStepSound,
    FlSwimTime,
    FlDuckTime,
    IStepLeft,
    Gamestate,
    Oldbuttons,
    Groupinfo,
    Iuser1,
    Iuser2,
    Iuser3,
    Iuser4,
];

const BYTES: &[Var] = &[
    Controller0,
    Controller1,
    Controller2,
    Controller3,
    Blending0,
    Blending1,
];

const ARRAYS: &[Var] = &[Controller, Blending];

const VECTORS: &[Var] = &[
    Origin,
    Oldorigin,
    Velocity,
    Basevelocity,
    Clbasevelocity,
    Movedir,
    Angles,
    Avelocity,
    VAngle,
    Endpos,
    Startpos,
    Absmin,
    Absmax,
    Mins,
    Maxs,
    Size,
    Rendercolor,
    ViewOfs,
    Vuser1,
    Vuser2,
    Vuser3,
    Vuser4,
    Punchangle,
];

const TEXTS2: &[Var] = &[Weaponmodel2, Viewmodel2];

const EDICTS2: &[Var] = &[ContainingEntity];

const EV_INT: &[Var] = &[
    Gamestate,
    Oldbuttons,
    Groupinfo,
    Iuser1,
    Iuser2,
    Iuser3,
    Iuser4,
    Weaponanim,
    Pushmsec,
    BInDuck,
    FlTimeStepSound,
    FlSwimTime,
    FlDuckTime,
    IStepLeft,
    Movetype,
    Solid,
    Skin,
    Body,
    Effects,
    LightLevel,
    Sequence,
    Gaitsequence,
    Modelindex,
    Playerclass,
    Waterlevel,
    Watertype,
    Spawnflags,
    Flags,
    Colormap,
    Team,
    Fixangle,
    Weapons,
    Rendermode,
    Renderfx,
    Button,
    Impulse,
    Deadflag,
];

const EV_FL: &[Var] = &[
    Impacttime,
    Starttime,
    Idealpitch,
    PitchSpeed,
    IdealYaw,
    YawSpeed,
    Ltime,
    Nextthink,
    Gravity,
    Friction,
    Frame,
    Animtime,
    Framerate,
    Health,
    Frags,
    Takedamage,
    MaxHealth,
    TeleportTime,
    Armortype,
    Armorvalue,
    DmgTake,
    DmgSave,
    Dmg,
    Dmgtime,
    Speed,
    AirFinished,
    PainFinished,
    RadsuitFinished,
    Scale,
    Renderamt,
    Maxspeed,
    Fov,
    FlFallVelocity,
    Fuser1,
    Fuser2,
    Fuser3,
    Fuser4,
];

const EV_VEC: &[Var] = &[
    Origin,
    Oldorigin,
    Velocity,
    Basevelocity,
    Clbasevelocity,
    Movedir,
    Angles,
    Avelocity,
    Punchangle,
    VAngle,
    Endpos,
    Startpos,
    Absmin,
    Absmax,
    Mins,
    Maxs,
    Size,
    Rendercolor,
    ViewOfs,
    Vuser1,
    Vuser2,
    Vuser3,
    Vuser4,
];

const EV_ENT: &[Var] = &[
    Chain,
    DmgInflictor,
    Enemy,
    Aiment,
    Owner,
    Groundentity,
    ContainingEntity,
    Euser1,
    Euser2,
    Euser3,
    Euser4,
];

const EV_SZ: &[Var] = &[
    Classname,
    Globalname,
    Model,
    Target,
    Targetname,
    Netname,
    Message,
    Noise,
    Noise1,
    Noise2,
    Noise3,
    Viewmodel2,
    Weaponmodel2,
];

const EV_BYTE: &[Var] = &[
    Controller0,
    Controller1,
    Controller2,
    Controller3,
    Blending0,
    Blending1,
];

fn pev_var(index: i32) -> Option<Var> {
    PEV.iter().find_map(|(first, vars)| {
        let at = usize::try_from(index.checked_sub(*first)?).ok()?;
        vars.get(at).copied()
    })
}

fn default_of(var: Var) -> Value {
    match var {
        v if EDICTS.contains(&v) || v == ContainingEntity => Value::Edict(None),
        v if TEXTS.contains(&v) || TEXTS2.contains(&v) => Value::Text(String::new()),
        v if FLOATS.contains(&v) => Value::Float(0.0),
        v if VECTORS.contains(&v) => Value::Vector(Vec3::ZERO),
        _ => Value::Int(0),
    }
}

/// A field the engine keeps.
fn read(v: &EntVars, var: Var) -> Option<Value> {
    use Value::{Byte, Bytes, Edict, Float, Int, Text, Vector};
    let rgb = |c: [u8; 3]| Vec3::from(c.map(f32::from));
    Some(match var {
        Fixangle => Int(v.fixangle),
        Modelindex => Int(v.modelindex.into()),
        Movetype => Int(v.movetype.into()),
        Solid => Int(v.solid.into()),
        Skin => Int(v.skin.into()),
        Body => Int(v.body.into()),
        Effects => Int(v.effects as i32),
        Sequence => Int(v.sequence.into()),
        Gaitsequence => Int(v.gaitsequence.into()),
        Rendermode => Int(v.rendermode.into()),
        Renderfx => Int(v.renderfx.into()),
        Deadflag => Int(v.deadflag),
        Button => Int(v.button),
        Impulse => Int(v.impulse),
        Spawnflags => Int(v.spawnflags as i32),
        Flags => Int(v.flags as i32),
        Colormap => Int(v.colormap.into()),
        Waterlevel => Int(v.waterlevel),
        Watertype => Int(v.watertype),
        Weaponanim => Int(v.weaponanim),
        Pushmsec => Int(v.pushmsec),
        BInDuck => Int(v.b_in_duck.into()),
        FlTimeStepSound => Int(v.fl_time_step_sound),
        FlSwimTime => Int(v.fl_swim_time),
        FlDuckTime => Int(v.fl_duck_time),
        IStepLeft => Int(v.i_step_left),
        Gamestate => Int(v.gamestate),
        Oldbuttons => Int(v.oldbuttons),
        Iuser1 => Int(v.iuser1),
        Iuser2 => Int(v.iuser2),
        Iuser3 => Int(v.iuser3),
        Iuser4 => Int(v.iuser4),
        Impacttime => Float(v.impacttime),
        Starttime => Float(v.starttime),
        IdealYaw => Float(v.ideal_yaw),
        Ltime => Float(v.ltime as f32),
        Nextthink => Float(v.nextthink as f32),
        Gravity => Float(v.gravity),
        Friction => Float(v.friction),
        Frame => Float(v.frame),
        Animtime => Float(v.animtime),
        Framerate => Float(v.framerate),
        Health => Float(v.health),
        TeleportTime => Float(v.teleport_time),
        Dmg => Float(v.dmg),
        Dmgtime => Float(v.dmgtime),
        Speed => Float(v.speed),
        AirFinished => Float(v.air_finished),
        PainFinished => Float(v.pain_finished),
        RadsuitFinished => Float(v.radsuit_finished),
        Scale => Float(v.scale),
        Renderamt => Float(v.renderamt.into()),
        Maxspeed => Float(v.max_speed),
        Fov => Float(v.fov),
        FlFallVelocity => Float(v.fl_fall_velocity),
        Fuser1 => Float(v.fuser1),
        Fuser2 => Float(v.fuser2),
        Fuser3 => Float(v.fuser3),
        Fuser4 => Float(v.fuser4),
        Frags => Float(v.frags),
        Origin => Vector(v.origin),
        Velocity => Vector(v.velocity),
        Basevelocity => Vector(v.basevelocity),
        Clbasevelocity => Vector(v.clbasevelocity),
        Movedir => Vector(v.movedir),
        Angles => Vector(v.angles),
        Avelocity => Vector(v.avelocity),
        Punchangle => Vector(v.punchangle),
        VAngle => Vector(v.v_angle),
        Endpos => Vector(v.endpos),
        Startpos => Vector(v.startpos),
        Absmin => Vector(v.absmin),
        Absmax => Vector(v.absmax),
        Mins => Vector(v.mins),
        Maxs => Vector(v.maxs),
        Size => Vector(v.size),
        ViewOfs => Vector(v.view_ofs),
        Vuser1 => Vector(v.vuser1),
        Vuser2 => Vector(v.vuser2),
        Vuser3 => Vector(v.vuser3),
        Vuser4 => Vector(v.vuser4),
        Rendercolor => Vector(rgb(v.rendercolor)),
        Enemy => Edict(v.enemy),
        Aiment => Edict(v.aiment),
        Owner => Edict(v.owner),
        Groundentity => Edict(v.groundentity),
        Classname => Text(v.classname.clone()),
        Model => Text(v.model.clone()),
        Target => Text(v.target.clone()),
        Targetname => Text(v.targetname.clone()),
        Controller0 => Byte(v.controller[0]),
        Controller1 => Byte(v.controller[1]),
        Controller2 => Byte(v.controller[2]),
        Controller3 => Byte(v.controller[3]),
        Blending0 => Byte(v.blending[0]),
        Blending1 => Byte(v.blending[1]),
        Controller => Bytes(v.controller.to_vec()),
        Blending => Bytes(v.blending.to_vec()),
        _ => return None,
    })
}

/// Writes a field the engine keeps; `false` for any other.
fn write(v: &mut EntVars, var: Var, value: &Value) -> bool {
    use Value::{Byte, Bytes, Edict, Float, Int, Text, Vector};
    match (var, value) {
        (Fixangle, Int(x)) => v.fixangle = *x,
        (Modelindex, Int(x)) => v.modelindex = *x as u16,
        (Movetype, Int(x)) => v.movetype = *x as u8,
        (Solid, Int(x)) => v.solid = *x as u8,
        (Skin, Int(x)) => v.skin = *x as i16,
        (Body, Int(x)) => v.body = *x as u8,
        (Effects, Int(x)) => v.effects = *x as u32,
        (Sequence, Int(x)) => v.sequence = *x as u16,
        (Gaitsequence, Int(x)) => v.gaitsequence = *x as u16,
        (Rendermode, Int(x)) => v.rendermode = *x as u8,
        (Renderfx, Int(x)) => v.renderfx = *x as u8,
        (Deadflag, Int(x)) => v.deadflag = *x,
        (Button, Int(x)) => v.button = *x,
        (Impulse, Int(x)) => v.impulse = *x,
        (Spawnflags, Int(x)) => v.spawnflags = *x as u32,
        (Flags, Int(x)) => v.flags = *x as u32,
        (Colormap, Int(x)) => v.colormap = *x as u16,
        (Waterlevel, Int(x)) => v.waterlevel = *x,
        (Watertype, Int(x)) => v.watertype = *x,
        (Weaponanim, Int(x)) => v.weaponanim = *x,
        (Pushmsec, Int(x)) => v.pushmsec = *x,
        (BInDuck, Int(x)) => v.b_in_duck = *x != 0,
        (FlTimeStepSound, Int(x)) => v.fl_time_step_sound = *x,
        (FlSwimTime, Int(x)) => v.fl_swim_time = *x,
        (FlDuckTime, Int(x)) => v.fl_duck_time = *x,
        (IStepLeft, Int(x)) => v.i_step_left = *x,
        (Gamestate, Int(x)) => v.gamestate = *x,
        (Oldbuttons, Int(x)) => v.oldbuttons = *x,
        (Iuser1, Int(x)) => v.iuser1 = *x,
        (Iuser2, Int(x)) => v.iuser2 = *x,
        (Iuser3, Int(x)) => v.iuser3 = *x,
        (Iuser4, Int(x)) => v.iuser4 = *x,
        (Impacttime, Float(x)) => v.impacttime = *x,
        (Starttime, Float(x)) => v.starttime = *x,
        (IdealYaw, Float(x)) => v.ideal_yaw = *x,
        (Ltime, Float(x)) => v.ltime = f64::from(*x),
        (Nextthink, Float(x)) => v.nextthink = f64::from(*x),
        (Gravity, Float(x)) => v.gravity = *x,
        (Friction, Float(x)) => v.friction = *x,
        (Frame, Float(x)) => v.frame = *x,
        (Animtime, Float(x)) => v.animtime = *x,
        (Framerate, Float(x)) => v.framerate = *x,
        (Health, Float(x)) => v.health = *x,
        (TeleportTime, Float(x)) => v.teleport_time = *x,
        (Dmg, Float(x)) => v.dmg = *x,
        (Dmgtime, Float(x)) => v.dmgtime = *x,
        (Speed, Float(x)) => v.speed = *x,
        (AirFinished, Float(x)) => v.air_finished = *x,
        (PainFinished, Float(x)) => v.pain_finished = *x,
        (RadsuitFinished, Float(x)) => v.radsuit_finished = *x,
        (Scale, Float(x)) => v.scale = *x,
        (Renderamt, Float(x)) => v.renderamt = *x as u8,
        (Maxspeed, Float(x)) => v.max_speed = *x,
        (Fov, Float(x)) => v.fov = *x,
        (FlFallVelocity, Float(x)) => v.fl_fall_velocity = *x,
        (Fuser1, Float(x)) => v.fuser1 = *x,
        (Fuser2, Float(x)) => v.fuser2 = *x,
        (Fuser3, Float(x)) => v.fuser3 = *x,
        (Fuser4, Float(x)) => v.fuser4 = *x,
        (Frags, Float(x)) => v.frags = *x,
        (Origin, Vector(x)) => v.origin = *x,
        (Velocity, Vector(x)) => v.velocity = *x,
        (Basevelocity, Vector(x)) => v.basevelocity = *x,
        (Clbasevelocity, Vector(x)) => v.clbasevelocity = *x,
        (Movedir, Vector(x)) => v.movedir = *x,
        (Angles, Vector(x)) => v.angles = *x,
        (Avelocity, Vector(x)) => v.avelocity = *x,
        (Punchangle, Vector(x)) => v.punchangle = *x,
        (VAngle, Vector(x)) => v.v_angle = *x,
        (Endpos, Vector(x)) => v.endpos = *x,
        (Startpos, Vector(x)) => v.startpos = *x,
        (Absmin, Vector(x)) => v.absmin = *x,
        (Absmax, Vector(x)) => v.absmax = *x,
        (Mins, Vector(x)) => v.mins = *x,
        (Maxs, Vector(x)) => v.maxs = *x,
        (Size, Vector(x)) => v.size = *x,
        (ViewOfs, Vector(x)) => v.view_ofs = *x,
        (Vuser1, Vector(x)) => v.vuser1 = *x,
        (Vuser2, Vector(x)) => v.vuser2 = *x,
        (Vuser3, Vector(x)) => v.vuser3 = *x,
        (Vuser4, Vector(x)) => v.vuser4 = *x,
        (Rendercolor, Vector(x)) => v.rendercolor = x.to_array().map(|c| c as u8),
        (Enemy, Edict(x)) => v.enemy = *x,
        (Aiment, Edict(x)) => v.aiment = *x,
        (Owner, Edict(x)) => v.owner = *x,
        (Groundentity, Edict(x)) => v.groundentity = *x,
        (Classname, Text(x)) => v.classname.clone_from(x),
        (Model, Text(x)) => v.model.clone_from(x),
        (Target, Text(x)) => v.target.clone_from(x),
        (Targetname, Text(x)) => v.targetname.clone_from(x),
        (Controller0, Byte(x)) => v.controller[0] = *x,
        (Controller1, Byte(x)) => v.controller[1] = *x,
        (Controller2, Byte(x)) => v.controller[2] = *x,
        (Controller3, Byte(x)) => v.controller[3] = *x,
        (Blending0, Byte(x)) => v.blending[0] = *x,
        (Blending1, Byte(x)) => v.blending[1] = *x,
        (Controller, Bytes(x)) if x.len() == 4 => v.controller.copy_from_slice(x),
        (Blending, Bytes(x)) if x.len() == 2 => v.blending.copy_from_slice(x),
        _ => return false,
    }
    true
}

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

fn player_slot(eng: &EngineApi<'_>, id: EdictId) -> Option<u8> {
    let player = (1..=u16::from(eng.max_clients())).contains(&id.index);
    player.then(|| (id.index - 1) as u8)
}

/// What the game keeps about a player beside the entity.
fn player_var(eng: &EngineApi<'_>, hooks: &dyn AmxxCsHooks, slot: u8, var: Var) -> Option<Value> {
    let flags = || eng.ent(eng.client_edict(slot)).map(|v| v.flags);
    Some(match var {
        Armorvalue => Value::Float(hooks.get_user_armor(slot, eng) as f32),
        Frags => Value::Float(hooks.get_user_frags(slot, eng) as f32),
        Takedamage if flags()? & FL_GODMODE != 0 => Value::Float(0.0),
        Takedamage => Value::Float(2.0),
        MaxHealth => Value::Float(100.0),
        Team => Value::Int(hooks.get_user_team(slot)),
        Weapons => Value::Int(hooks.user_weapons(slot) as i32),
        Netname => Value::Text(eng.client_key(slot, "name").unwrap_or("").to_string()),
        _ => return None,
    })
}

/// True once the game has taken over the value.
fn set_player_var(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    slot: u8,
    var: Var,
    value: &Value,
) -> bool {
    let Value::Float(x) = *value else {
        return false;
    };
    match var {
        Health => hooks.set_pev_health(slot, eng, x),
        Maxspeed => hooks.set_user_maxspeed(slot, eng, x),
        Frags => {
            hooks.set_user_frags(slot, eng, x as i32);
            true
        }
        Armorvalue => {
            let ent = u16::from(slot) + 1;
            let kind = hooks.ent_data(ent, eng, "m_iKevlar", 0);
            let kind = kind.unwrap_or(0);
            hooks.set_user_armor(slot, eng, x as i32, kind);
            true
        }
        Takedamage => {
            let id = eng.client_edict(slot);
            if let Some(v) = eng.ent_mut(id) {
                v.flags &= !FL_GODMODE;
                if x == 0.0 {
                    v.flags |= FL_GODMODE;
                }
            }
            true
        }
        _ => false,
    }
}

/// A field of an entity, as every kind of plugin sees it.
pub fn get(
    eng: &EngineApi<'_>,
    hooks: &dyn AmxxCsHooks,
    memory: &SharedEntityMemory,
    id: EdictId,
    var: Var,
) -> Value {
    if let Some(value) = player_slot(eng, id).and_then(|slot| player_var(eng, hooks, slot, var)) {
        return value;
    }
    let Some(v) = eng.ent(id) else {
        return default_of(var);
    };
    let model = |index| Value::Text(eng.model_name(index).unwrap_or("").to_string());
    match var {
        Viewmodel2 => return model(v.viewmodel),
        Weaponmodel2 => return model(v.weaponmodel),
        ContainingEntity => return Value::Edict(Some(id)),
        _ => {}
    }
    read(v, var).unwrap_or_else(|| {
        let memory = lock(memory);
        let kept = memory.vars.get(&(id.index, var));
        match kept.filter(|(owner, _)| *owner == id) {
            Some((_, value)) => value.clone(),
            None => default_of(var),
        }
    })
}

/// Writes a field. `value` has the kind that [`get`] gives.
pub fn set(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    memory: &SharedEntityMemory,
    id: EdictId,
    var: Var,
    value: Value,
) {
    if let Some(slot) = player_slot(eng, id)
        && set_player_var(eng, hooks, slot, var, &value)
    {
        return;
    }
    if let (Viewmodel2 | Weaponmodel2, Value::Text(name)) = (var, &value) {
        let index = eng.model_index(name).unwrap_or(0);
        if let Some(v) = eng.ent_mut(id) {
            if var == Viewmodel2 {
                v.viewmodel = index;
            } else {
                v.weaponmodel = index;
            }
        }
        return;
    }
    let Some(v) = eng.ent_mut(id) else {
        return;
    };
    if !write(v, var, &value) {
        // The engine and the game never look at this one: it is kept for the plugins.
        lock(memory).vars.insert((id.index, var), (id, value));
    }
}

/// The field with this name of `entvars_t`, in small letters with the words apart: `nextthink`,
/// `max_health`, `v_angle`. The models in the hands of a player are `viewmodel` and `weaponmodel`.
pub fn field(name: &str) -> Option<Var> {
    static NAMES: OnceLock<HashMap<String, Var>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let all = PEV.iter().flat_map(|(_, vars)| vars.iter().copied());
        let hidden = [Viewmodel, Weaponmodel, Viewmodel2, Weaponmodel2];
        let plain = all.filter(|v| !hidden.contains(v)).map(|v| {
            let mut name = String::new();
            for (at, c) in format!("{v:?}").char_indices() {
                if c.is_ascii_uppercase() && at > 0 {
                    name.push('_');
                }
                name.push(c.to_ascii_lowercase());
            }
            (name, v)
        });
        let models = [
            ("viewmodel".to_string(), Viewmodel2),
            ("weaponmodel".to_string(), Weaponmodel2),
        ];
        plain.chain(models).collect()
    });
    names.get(name).copied()
}

impl AmxxNativeDispatch<'_, '_> {
    pub(crate) fn entity_var(&self, id: EdictId, var: Var) -> Value {
        get(self.eng, self.hooks, &self.state.entities, id, var)
    }

    pub(crate) fn set_entity_var(&mut self, id: EdictId, var: Var, value: Value) {
        set(self.eng, self.hooks, &self.state.entities, id, var, value);
    }

    /// An int field; those that hold a string give its number in the string table.
    fn int_var(&mut self, id: EdictId, var: Var) -> i32 {
        let var = match var {
            Viewmodel => Viewmodel2,
            Weaponmodel => Weaponmodel2,
            v => v,
        };
        match self.entity_var(id, var) {
            Value::Int(x) => x,
            Value::Byte(x) => x.into(),
            Value::Text(s) => self.state.fakemeta.alloc_string(s),
            Value::Edict(e) => e.map_or(0, |e| e.index.into()),
            _ => 0,
        }
    }

    fn set_int_var(&mut self, id: EdictId, var: Var, value: i32) {
        let name = || self.state.fakemeta.string_from_index(value);
        let (var, value) = match var {
            Viewmodel => (Viewmodel2, Value::Text(name().unwrap_or("").to_string())),
            Weaponmodel => (Weaponmodel2, Value::Text(name().unwrap_or("").to_string())),
            v => (v, Value::Int(value)),
        };
        self.set_entity_var(id, var, value);
    }

    fn live_entity(&self, ent: i32) -> Option<EdictId> {
        self.resolve_edict(ent)
            .filter(|&id| self.eng.ent(id).is_some())
    }

    fn engine_entity(&self, vm: &PawnVm, p: i32) -> Result<EdictId, AmxError> {
        let ent = vm.param(p, 1)?;
        match self.live_entity(ent) {
            Some(id) => Ok(id),
            None => fail(format!("Invalid entity {ent}")),
        }
    }
}

fn text_of(value: &Value) -> String {
    let list = |b: &[u8]| b.iter().map(u8::to_string).collect::<Vec<_>>().join(" ");
    match value {
        Value::Int(x) => x.to_string(),
        Value::Byte(x) => x.to_string(),
        Value::Edict(e) => e.map_or(0, |e| e.index).to_string(),
        Value::Float(x) => format!("{x:.6}"),
        Value::Vector(v) => format!("{:.6} {:.6} {:.6}", v.x, v.y, v.z),
        Value::Bytes(b) => list(b),
        Value::Text(s) => s.clone(),
    }
}

/// A weapon in a player's hands has no entity of its own here; its owner and class are known.
fn held_weapon(d: &AmxxNativeDispatch<'_, '_>, ent: i32, var: Var) -> Option<Value> {
    let (slot, weapon) = decode_weapon_ent(ent)?;
    Some(match var {
        Owner => Value::Edict(Some(d.eng.client_edict(slot))),
        Classname => {
            let name = csw_to_weapon_name(weapon.into()).unwrap_or("");
            Value::Text(name.to_string())
        }
        v => default_of(v),
    })
}

/// `pev(index, field, ...)`: how the answer is given depends on the number of arguments.
fn pev(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Res {
    let (ent, field) = (vm.param(p, 1)?, vm.param(p, 2)?);
    let held = decode_weapon_ent(ent).is_some();
    let id = d.live_entity(ent);
    if id.is_none() && !held {
        return fail("Invalid entity".into());
    }
    let Some(var) = pev_var(field) else {
        return fail(format!("Undefined pev index: {field}"));
    };
    let value = match (held_weapon(d, ent, var), id) {
        (Some(value), _) => value,
        (None, Some(id)) if matches!(var, Viewmodel | Weaponmodel) => {
            Value::Int(d.int_var(id, var))
        }
        (None, Some(id)) => d.entity_var(id, var),
        (None, None) => default_of(var),
    };
    let handle =
        |d: &mut AmxxNativeDispatch<'_, '_>, s: &str| d.state.fakemeta.alloc_string(s.to_string());
    let wrong = || fail("Invalid return type".into());
    match vm.param_count(p)? - 2 {
        0 => match value {
            Value::Int(x) => Ok(x),
            Value::Byte(x) => Ok(x.into()),
            Value::Edict(e) => Ok(e.map_or(0, |e| e.index.into())),
            Value::Float(x) => Ok(x as i32),
            Value::Text(s) => Ok(handle(d, &s)),
            _ => wrong(),
        },
        1 => {
            let out = vm.param(p, 3)?;
            let float = |x: f32| x.to_bits() as i32;
            match value {
                // An int is given as a float here.
                Value::Int(x) => vm.write_cell(out, float(x as f32))?,
                Value::Byte(x) => vm.write_cell(out, float(x.into()))?,
                Value::Float(x) => vm.write_cell(out, float(x))?,
                Value::Vector(v) => write_amx_vec3(vm, out, v)?,
                Value::Bytes(b) => {
                    for (addr, x) in (out..).step_by(4).zip(b) {
                        vm.write_cell(addr, x.into())?;
                    }
                }
                Value::Edict(_) | Value::Text(_) => return wrong(),
            }
            Ok(1)
        }
        2 => {
            let (out, max) = (vm.param(p, 3)?, vm.arg(p, 4)?.max(0) as usize);
            let text = text_of(&value);
            Ok(vm.set_amx_string(out, &text, max)? as i32)
        }
        3 => {
            let Value::Text(s) = value else {
                return wrong();
            };
            let (pointer, out, max) = (vm.param(p, 3)?, vm.param(p, 4)?, vm.arg(p, 5)?);
            let number = handle(d, &s);
            vm.write_cell(pointer, number)?;
            Ok(vm.set_amx_string(out, &s, max.max(0) as usize)? as i32)
        }
        _ => fail(format!("Unknown pev index or return combination {field}")),
    }
}

fn set_pev(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Res {
    let Some(id) = d.live_entity(vm.param(p, 1)?) else {
        return fail("Invalid entity".into());
    };
    let field = vm.param(p, 2)?;
    let Some(var) = pev_var(field) else {
        return fail(format!("Undefined pev index: {field}"));
    };
    let given = vm.param(p, 3)?;
    let cell = vm.read_cell(given)?;
    let value = match default_of(var) {
        Value::Float(_) => Value::Float(f32::from_bits(cell as u32)),
        Value::Vector(_) => Value::Vector(read_amx_vec3(vm, given)?),
        Value::Text(_) => Value::Text(vm.get_amx_string(given)?),
        Value::Edict(_) => Value::Edict(d.live_entity(cell)),
        _ if BYTES.contains(&var) => Value::Byte(cell as u8),
        _ if ARRAYS.contains(&var) => {
            let count = if var == Controller { 4 } else { 2 };
            let cells = (given..).step_by(4).take(count);
            let bytes = cells.map(|a| Ok(vm.read_cell(a)? as u8));
            Value::Bytes(bytes.collect::<Result<_, AmxError>>()?)
        }
        _ => {
            d.set_int_var(id, var, cell);
            return Ok(1);
        }
    };
    d.set_entity_var(id, var, value);
    Ok(1)
}

fn set_pev_string(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Res {
    let Some(id) = d.live_entity(vm.param(p, 1)?) else {
        return fail("Invalid entity".into());
    };
    let var = pev_var(vm.param(p, 2)?).filter(|v| TEXTS.contains(v) || TEXTS2.contains(v));
    let Some(var) = var else {
        return fail("Non-string field passed to set_pev_string!".into());
    };
    let text = d.state.fakemeta.string_from_index(vm.param(p, 3)?);
    let text = text.unwrap_or("").to_string();
    d.set_entity_var(id, var, Value::Text(text));
    Ok(1)
}

fn listed(vars: &[Var], key: i32) -> Option<Var> {
    vars.get(usize::try_from(key).ok()?).copied()
}

/// The entity and field of an `entity_get_*` call; the field is unknown for a number that is not
/// in the list.
fn asked(
    d: &AmxxNativeDispatch<'_, '_>,
    vm: &PawnVm,
    p: i32,
    vars: &[Var],
) -> Result<Option<Value>, AmxError> {
    let Some(var) = listed(vars, vm.param(p, 2)?) else {
        return Ok(None);
    };
    if let Some(value) = held_weapon(d, vm.param(p, 1)?, var) {
        return Ok(Some(value));
    }
    let id = d.engine_entity(vm, p)?;
    Ok(Some(d.entity_var(id, var)))
}

fn get_edict(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32, none: i32) -> Res {
    Ok(match asked(d, vm, p, EV_ENT)? {
        Some(Value::Edict(Some(e))) => e.index.into(),
        _ => none,
    })
}

/// The entity and field of an `entity_set_*` call.
fn target(
    d: &AmxxNativeDispatch<'_, '_>,
    vm: &PawnVm,
    p: i32,
    vars: &[Var],
) -> Result<Option<(EdictId, Var)>, AmxError> {
    let id = d.engine_entity(vm, p)?;
    Ok(listed(vars, vm.param(p, 2)?).map(|var| (id, var)))
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("pev", pev),
    ("set_pev", set_pev),
    ("set_pev_string", set_pev_string),
    ("entity_get_int", |d, vm, p| {
        let var = listed(EV_INT, vm.param(p, 2)?);
        if decode_weapon_ent(vm.param(p, 1)?).is_some() {
            return Ok(0);
        }
        let id = d.engine_entity(vm, p)?;
        Ok(var.map_or(0, |var| d.int_var(id, var)))
    }),
    ("entity_get_float", |d, vm, p| {
        Ok(match asked(d, vm, p, EV_FL)? {
            Some(Value::Float(x)) => x.to_bits() as i32,
            _ => 0,
        })
    }),
    ("entity_get_byte", |d, vm, p| {
        Ok(match asked(d, vm, p, EV_BYTE)? {
            Some(Value::Byte(x)) => x.into(),
            _ => 0,
        })
    }),
    ("entity_get_vector", |d, vm, p| {
        let Some(Value::Vector(v)) = asked(d, vm, p, EV_VEC)? else {
            return Ok(0);
        };
        write_amx_vec3(vm, vm.param(p, 3)?, v)?;
        Ok(1)
    }),
    ("entity_get_string", |d, vm, p| {
        let Some(Value::Text(s)) = asked(d, vm, p, EV_SZ)? else {
            return Ok(0);
        };
        let max = vm.param(p, 4)?.max(0) as usize;
        Ok(vm.set_amx_string(vm.param(p, 3)?, &s, max)? as i32)
    }),
    ("entity_get_edict", |d, vm, p| get_edict(d, vm, p, 0)),
    ("entity_get_edict2", |d, vm, p| get_edict(d, vm, p, -1)),
    ("entity_set_int", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_INT)? else {
            return Ok(0);
        };
        d.set_int_var(id, var, vm.param(p, 3)?);
        Ok(1)
    }),
    ("entity_set_float", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_FL)? else {
            return Ok(0);
        };
        d.set_entity_var(id, var, Value::Float(vm.param_f32(p, 3)?));
        Ok(1)
    }),
    ("entity_set_byte", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_BYTE)? else {
            return Ok(0);
        };
        d.set_entity_var(id, var, Value::Byte(vm.param(p, 3)?.clamp(0, 255) as u8));
        Ok(1)
    }),
    ("entity_set_vector", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_VEC)? else {
            return Ok(0);
        };
        d.set_entity_var(id, var, Value::Vector(read_amx_vec3(vm, vm.param(p, 3)?)?));
        Ok(1)
    }),
    ("entity_set_string", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_SZ)? else {
            return Ok(0);
        };
        d.set_entity_var(id, var, Value::Text(vm.param_string(p, 3)?));
        Ok(1)
    }),
    ("entity_set_edict", |d, vm, p| {
        let Some((id, var)) = target(d, vm, p, EV_ENT)? else {
            return Ok(0);
        };
        let other = Some(vm.param(p, 3)?).filter(|&e| e > 0);
        let other = other.and_then(|e| d.live_entity(e));
        d.set_entity_var(id, var, Value::Edict(other));
        Ok(1)
    }),
];
