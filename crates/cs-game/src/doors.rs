//! Sliding doors, rotating doors, momentary doors, and `func_water`
//! ported from ReGameDLL_CS (`doors.cpp` / `doors.h`).

use cs_engine::collision::CONTENTS_WATER;
use cs_engine::consts::{MOVETYPE_PUSH, SOLID_BBOX, SOLID_BSP, SOLID_NOT};
use cs_engine::{EdictId, EngineApi, EntVars};
use glam::Vec3;

use crate::GameState;
use crate::entity::{
    DoorBlockSource, FCAP_ACROSS_TRANSITION, FCAP_IMPULSE_USE, GameEntity, UseType, with_entity,
};
use crate::menus::atoi;
use crate::player::{ATTN_NORM, DEAD_NO, PITCH_NORM, dmg};
use crate::targets::{is_master_triggered, use_targets};
use crate::toggle::{angular_move, angular_move_done, linear_move, linear_move_done};
use crate::world::{atof, atof_byte, brush_model_number, set_movedir};

const CHAN_STATIC: u8 = 6;
/// `SF_DOOR_SILENT` (`BIT(31)`): the door makes no move / stop sounds.
const SF_DOOR_SILENT: u32 = 1 << 31;

/// One half of `locksound_t`: what a door says when it is locked, or when it opens.
#[derive(Debug, Clone, Default)]
struct LockSound {
    sample: Option<&'static str>,
    /// The group of sentences, the number of the next one, and whether all have been said.
    group: Option<&'static str>,
    next: i32,
    done: bool,
}

/// `locksound_t` of `CBaseDoor::m_ls`.
#[derive(Debug, Clone, Default)]
pub(crate) struct LockSounds {
    locked: LockSound,
    unlocked: LockSound,
    /// `flwaitSound` and `flwaitSentence`: server time before which neither plays again.
    wait_sound: f64,
    wait_sentence: f64,
}

/// The groups the numbers of `locked_sentence` and `unlocked_sentence` mean, from 1 on
/// (`0x1005BEB0`, `0x1006E9F0`).
const LOCKED_GROUPS: [&str; 9] = [
    "NA", "ND", "NF", "NFIRE", "NCHEM", "NRAD", "NCON", "NH", "NG",
];
const UNLOCKED_GROUPS: [&str; 8] = ["EA", "ED", "EF", "EFIRE", "ECHEM", "ERAD", "ECON", "EH"];

impl LockSounds {
    /// The `locked_sound` / `unlocked_sound` keys (`ButtonSound` table), precached, and the
    /// `locked_sentence` / `unlocked_sentence` keys.
    pub(crate) fn from_keys(eng: &mut EngineApi<'_>, keys: &[(String, String)]) -> Self {
        let pick = |eng: &mut EngineApi<'_>, key: &str| {
            // Only a number that is not 0 sets a sound (`0x1005BEB0`, `0x1006E9F0`).
            let idx = key_str(keys, key).map_or(0, atof_byte);
            let sample = (idx != 0).then(|| crate::buttons::button_sound(i32::from(idx)))?;
            let _ = eng.precache_sound(sample);
            Some(sample)
        };
        let mut half = |sound: &str, sentence: &str, groups: &[&'static str]| {
            let number = key_str(keys, sentence).map_or(0, atof_byte);
            LockSound {
                sample: pick(eng, sound),
                group: groups.get(usize::from(number).wrapping_sub(1)).copied(),
                ..LockSound::default()
            }
        };
        Self {
            locked: half("locked_sound", "locked_sentence", &LOCKED_GROUPS),
            unlocked: half("unlocked_sound", "unlocked_sentence", &UNLOCKED_GROUPS),
            wait_sound: 0.0,
            wait_sentence: 0.0,
        }
    }

    /// `PlayLockSounds(pev, &m_ls, flocked, fbutton)` (mp.dll `0x1006E7C0`): the locked or the
    /// unlocked sound on `CHAN_ITEM`, then none for 3 s (0.5 s for a button); and the next
    /// sentence of its group, then none for 6 s, until all have been said. Beside a sentence the
    /// sound is quieter.
    pub(crate) fn play(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        locked: bool,
        button: bool,
    ) {
        let now = eng.time();
        let (half, other) = if locked {
            (&mut self.locked, &mut self.unlocked)
        } else {
            (&mut self.unlocked, &mut self.locked)
        };
        let sample = half.sample.filter(|_| now > self.wait_sound);
        let speaks = !half.done && now > self.wait_sentence;
        let group = half.group.filter(|_| speaks);
        if let Some(s) = sample {
            let volume = if group.is_some() { 0.25 } else { 1.0 };
            eng.emit_sound(
                id,
                crate::player::CHAN_ITEM,
                s,
                volume,
                ATTN_NORM,
                PITCH_NORM,
            );
            self.wait_sound = now + if button { 0.5 } else { 3.0 };
        }
        if let Some(group) = group {
            let next = crate::sentences::play_next(g, eng, id, group, half.next);
            half.done = next == half.next;
            half.next = next;
            other.next = 0;
            self.wait_sentence = now + 6.0;
        }
    }
}

/// An alive entity that opens a door by touch (`CBaseDoor::DoorTouch` ignores the dead: players
/// and hostages are what touches a door in a match).
fn touch_opens_door(eng: &EngineApi<'_>, other: EdictId) -> bool {
    eng.ent(other).is_some_and(|v| v.deadflag == DEAD_NO)
}

/// "give health if player opened the door (medikit)": `DoorActivate` with the `healthvalue` key.
fn give_health(g: &mut GameState, eng: &mut EngineApi<'_>, activator: Option<EdictId>, health: u8) {
    if health != 0
        && let Some(slot) = activator.and_then(|a| crate::player::player_slot(g, eng, a))
    {
        crate::player::take_health(g, eng, slot as u8, f32::from(health), 0);
    }
}

/// The toggle state a door was in when a move began decides which sounds start (`DoorGoUp`
/// plays the moving sound only when the door was at rest, never when it reverses).
fn start_moving_sound(
    eng: &mut EngineApi<'_>,
    id: EdictId,
    prev: DoorState,
    going_up: bool,
    sample: &str,
) {
    let (reverse, same) = if going_up {
        (DoorState::GoingDown, DoorState::GoingUp)
    } else {
        (DoorState::GoingUp, DoorState::GoingDown)
    };
    let silent = eng
        .ent(id)
        .is_none_or(|v| v.spawnflags & SF_DOOR_SILENT != 0);
    if prev != reverse && !silent && prev != same {
        eng.emit_sound(id, CHAN_STATIC, sample, 1.0, ATTN_NORM, PITCH_NORM);
    }
}

/// `DoorHitTop` / `DoorHitBottom`: "stop the moving sound, play the arrived sound" unless
/// the door is silent.
fn arrived_sounds(eng: &mut EngineApi<'_>, id: EdictId, moving: &str, stop: &str) {
    if eng
        .ent(id)
        .is_none_or(|v| v.spawnflags & SF_DOOR_SILENT != 0)
    {
        return;
    }
    eng.stop_sound(id, CHAN_STATIC, moving);
    eng.emit_sound(id, CHAN_STATIC, stop, 1.0, ATTN_NORM, PITCH_NORM);
}

/// The side a rotating door swings to (mp.dll `CBaseDoor::DoorGoUp` `0x1006DD70`): `-1.0` or
/// `1.0` from where the activator stands against the door's box in the XY plane, flipped for
/// a door that was closing (a reversal from `Blocked`).
fn rotating_swing_sign(door: &cs_engine::edict::EntVars, act: Vec3, was_going_down: bool) -> f32 {
    let (ox, oy) = (door.origin.x, door.origin.y);
    let (min_x, max_x) = (ox + door.mins.x, ox + door.maxs.x);
    let (min_y, max_y) = (oy + door.mins.y, oy + door.maxs.y);
    let (dx, dy) = (act.x - ox, act.y - oy);
    let dominant_y = dy.abs() > dx.abs();
    let base = if min_x <= act.x {
        if act.x <= max_x {
            if min_y > act.y {
                Some(dx <= 0.0)
            } else if act.y <= max_y {
                None
            } else {
                Some(dx >= 0.0)
            }
        } else if min_y > act.y {
            Some(if dominant_y { dy <= 0.0 } else { dx <= 0.0 })
        } else if act.y <= max_y || dominant_y {
            Some(dy <= 0.0)
        } else {
            Some(dx >= 0.0)
        }
    } else if min_y > act.y {
        Some(if dominant_y { dy >= 0.0 } else { dx <= 0.0 })
    } else if act.y <= max_y || dominant_y {
        Some(dy >= 0.0)
    } else {
        Some(dx >= 0.0)
    };
    // `None`: the activator is inside the box, the door swings "forward".
    let sign = match base {
        Some(true) => -1.0,
        _ => 1.0,
    };
    if was_going_down { -sign } else { sign }
}

/// `noise1` / `noise2` of a door without a sound: silence, but it is sent like any other sound
/// (`CWorld::Precache` precaches it).
const NULL_SOUND: &str = "common/null.wav";

fn door_move_sound(index: u8) -> &'static str {
    match index {
        1 => "doors/doormove1.wav",
        2 => "doors/doormove2.wav",
        3 => "doors/doormove3.wav",
        4 => "doors/doormove4.wav",
        5 => "doors/doormove5.wav",
        6 => "doors/doormove6.wav",
        7 => "doors/doormove7.wav",
        8 => "doors/doormove8.wav",
        9 => "doors/doormove9.wav",
        10 => "doors/doormove10.wav",
        _ => NULL_SOUND,
    }
}

fn door_stop_sound(index: u8) -> &'static str {
    match index {
        1 => "doors/doorstop1.wav",
        2 => "doors/doorstop2.wav",
        3 => "doors/doorstop3.wav",
        4 => "doors/doorstop4.wav",
        5 => "doors/doorstop5.wav",
        6 => "doors/doorstop6.wav",
        7 => "doors/doorstop7.wav",
        8 => "doors/doorstop8.wav",
        _ => NULL_SOUND,
    }
}

/// The sound one of the `movesnd` / `stopsnd` keys picks from its table, precached. The keys
/// `noise1` and `noise2` of the map are overwritten by it (`CBaseDoor::Precache` `0x1006E9F0`).
fn door_sound(
    eng: &mut EngineApi<'_>,
    keys: &[(String, String)],
    key: &str,
    table: fn(u8) -> &'static str,
) -> &'static str {
    let sample = table(key_str(keys, key).map_or(0, atof_byte));
    if sample != NULL_SOUND {
        let _ = eng.precache_sound(sample);
    }
    sample
}

/// A number key; 0 without one, as the zeroed object has it.
fn key_num(keys: &[(String, String)], name: &str) -> f32 {
    key_str(keys, name).map_or(0.0, atof)
}

/// `pev->speed` of a door: 100 for 0 or no key.
fn door_speed(keys: &[(String, String)]) -> f32 {
    match key_num(keys, "speed") {
        0.0 => 100.0,
        speed => speed,
    }
}

const SF_DOOR_START_OPEN: u32 = 1 << 0;
const SF_DOOR_ROTATE_BACKWARDS: u32 = 1 << 1;
const SF_DOOR_PASSABLE: u32 = 1 << 3;
const SF_DOOR_ROTATE_ONEWAY: u32 = 1 << 4;
const SF_DOOR_NO_AUTO_RETURN: u32 = 1 << 5;
const SF_DOOR_ROTATE_X_AXIS: u32 = 1 << 6;
const SF_DOOR_ROTATE_Y_AXIS: u32 = 1 << 7;
const SF_DOOR_USE_ONLY: u32 = 1 << 8;
/// `SF_DOOR_ACTUALLY_WATER` (`BIT(31)`, ReGameDLL `doors.h`): marks a water-contents door.
const SF_DOOR_ACTUALLY_WATER: u32 = 1 << 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DoorState {
    #[default]
    AtBottom,
    GoingUp,
    AtTop,
    GoingDown,
}

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn door_solid(eng: &EngineApi<'_>, id: EdictId, passable: bool) -> Option<u8> {
    let v = eng.ent(id)?;
    if brush_model_number(&v.model).is_some() {
        Some(if passable { SOLID_NOT } else { SOLID_BSP })
    } else if !eng.has_world_collision() || (v.maxs - v.mins).length_squared() > 0.0 {
        Some(if passable { SOLID_NOT } else { SOLID_BBOX })
    } else {
        None
    }
}

/// The "Block all door pieces with the same targetname here" loop of `CBaseDoor::Blocked`
/// (`mp.dll` `0x1006d880`): every other `func_door` / `func_door_rotating` sharing this door's
/// `targetname` whose `wait >= 0` is realigned when it moves exactly like this door, then this
/// door's moving sound is stopped (unless the silent bit 31 is set) and the partner is
/// reversed.
fn door_block_partners(g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, move_sound: &str) {
    let Some(src) = eng.ent(id).map(|v| {
        (
            v.targetname.clone(),
            DoorBlockSource {
                origin: v.origin,
                angles: v.angles,
                velocity: v.velocity,
                avelocity: v.avelocity,
            },
            v.spawnflags,
        )
    }) else {
        return;
    };
    let (targetname, source, spawnflags) = src;
    if targetname.is_empty() {
        return;
    }
    let mut after = None;
    while let Some(partner) = crate::targets::find_by_targetname(eng, after, &targetname) {
        after = Some(partner);
        if partner == id {
            continue;
        }
        let is_door = eng
            .ent(partner)
            .is_some_and(|v| v.classname == "func_door" || v.classname == "func_door_rotating");
        if !is_door {
            continue;
        }
        let mut handled = false;
        with_entity(g, eng, partner, |entity, g, eng| {
            handled = entity.door_block_partner(g, eng, partner, &source);
        });
        if handled && spawnflags & SF_DOOR_ACTUALLY_WATER == 0 {
            eng.stop_sound(id, CHAN_STATIC, move_sound);
        }
    }
}

/// Where a sliding door or button ends: its size along `movedir` less `lip`. The size of a brush
/// model is two units more than in the map (`Mod_LoadSubmodels`), which `CBaseDoor::Spawn`
/// (`mp.dll` `0x1006f3ff`), `CMomentaryDoor::Spawn` (`0x1006f5c9`) and `CBaseButton::Spawn`
/// (`0x1005c815`) take off again. A `lip` above the size moves it the other way.
pub(crate) fn slide_end(v: &EntVars, lip: f32) -> Vec3 {
    let way = v.movedir * (v.maxs - v.mins - Vec3::splat(2.0));
    let travel = way.abs().as_dvec3().element_sum() - f64::from(lip);
    v.origin + v.movedir * travel as f32
}

/// Sliding brush door (`func_door`) and non-solid water brush (`func_water`).
#[derive(Clone)]
pub(crate) struct FuncDoor {
    class: &'static str,
    pos1: Vec3,
    pos2: Vec3,
    speed: f32,
    wait: f32,
    damage: f32,
    master: String,
    /// `pev->noise1` and `pev->noise2`.
    move_sound: &'static str,
    stop_sound: &'static str,
    lock: LockSounds,
    /// `m_bHealthValue`.
    health_value: u8,
    /// `pev->netname`: fired when the door has opened (`SF_DOOR_START_OPEN`) or closed.
    netname: String,
    /// `m_hActivator`.
    activator: Option<EdictId>,
    use_only: bool,
    /// Whether `m_pfnTouch` is `DoorTouch`: off after a touch opened the door until it arrives.
    /// A door opened by a use keeps it on.
    touch_armed: bool,
    start_open: bool,
    is_water: bool,
    state: DoorState,
    /// `CBaseDoor::m_flBlockedTime`: `Blocked` reverses the door at most every 0.25 s.
    blocked_time: f32,
}

impl FuncDoor {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            pos1: Vec3::ZERO,
            pos2: Vec3::ZERO,
            speed: 100.0,
            wait: 0.0,
            damage: 0.0,
            master: String::new(),
            move_sound: NULL_SOUND,
            stop_sound: NULL_SOUND,
            lock: LockSounds::default(),
            health_value: 0,
            netname: String::new(),
            activator: None,
            use_only: false,
            touch_armed: true,
            start_open: false,
            is_water: false,
            state: DoorState::AtBottom,
            blocked_time: 0.0,
        }
    }

    /// `CBaseDoor::DoorActivate` (mp.dll `0x1006DB80`): a door that stays open until used
    /// again (`SF_DOOR_NO_AUTO_RETURN`) closes; any other opens, with the unlocked sound.
    /// `false` when its `master` says no.
    fn door_activate(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) -> bool {
        if !is_master_triggered(g, eng, &self.master, self.activator) {
            return false;
        }
        let no_auto_return = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0);
        if no_auto_return && self.state == DoorState::AtTop {
            self.go_down(g, eng, id);
        } else {
            give_health(g, eng, self.activator, self.health_value);
            self.lock.play(g, eng, id, false, false);
            self.go_up(g, eng, id);
        }
        true
    }

    /// "in DOOR_WAIT, the door returns after `m_flWait`" (-1: never).
    fn wait_open(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = if self.wait == -1.0 {
                -1.0
            } else {
                v.ltime + f64::from(self.wait)
            };
        }
    }

    /// `CBaseDoor::DoorHitTop`.
    fn hit_top(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        arrived_sounds(eng, id, self.move_sound, self.stop_sound);
        self.state = DoorState::AtTop;
        // "In flip-flop mode, re-instate touch method" (`0x1006e235`).
        if !self.use_only
            && eng
                .ent(id)
                .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0)
        {
            self.touch_armed = true;
        }
        let (no_auto_return, start_open) = eng.ent(id).map_or((false, false), |v| {
            (
                v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0,
                v.spawnflags & SF_DOOR_START_OPEN != 0,
            )
        });
        if !no_auto_return {
            self.wait_open(eng, id);
        }
        let activator = self.activator;
        if !self.netname.is_empty() && start_open {
            let name = self.netname.clone();
            crate::targets::fire_targets(g, eng, &name, activator, Some(id), UseType::Toggle, 0.0);
        }
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
    }

    /// `CBaseDoor::DoorHitBottom`.
    fn hit_bottom(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        arrived_sounds(eng, id, self.move_sound, self.stop_sound);
        self.state = DoorState::AtBottom;
        self.touch_armed = !self.use_only;
        let start_open = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_START_OPEN != 0);
        let activator = self.activator;
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
        if !self.netname.is_empty() && !start_open {
            let name = self.netname.clone();
            crate::targets::fire_targets(g, eng, &name, activator, Some(id), UseType::Toggle, 0.0);
        }
    }

    fn go_up(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let prev = self.state;
        self.state = DoorState::GoingUp;
        start_moving_sound(eng, id, prev, true, self.move_sound);
        let dest = self.pos2;
        if linear_move(eng, id, dest, self.speed) {
            self.hit_top(g, eng, id);
        }
    }

    fn go_down(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let prev = self.state;
        self.state = DoorState::GoingDown;
        start_moving_sound(eng, id, prev, false, self.move_sound);
        let dest = self.pos1;
        if linear_move(eng, id, dest, self.speed) {
            self.hit_bottom(g, eng, id);
        }
    }
}

impl GameEntity for FuncDoor {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn object_caps(&self) -> i32 {
        if self.use_only {
            FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
        } else {
            FCAP_ACROSS_TRANSITION
        }
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let skin = key_str(keys, "skin")
            .map(|s| atoi(s).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
        let lip = key_num(keys, "lip");
        // `CBaseDoor::KeyValue` (`mp.dll` `0x1006e390`): an eighth of the value in the map.
        let wave_height = key_str(keys, "WaveHeight").map(|v| atof(v) * 0.125);
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.speed = door_speed(keys);
        self.wait = key_num(keys, "wait");
        self.damage = key_num(keys, "dmg");
        self.move_sound = door_sound(eng, keys, "movesnd", door_move_sound);
        self.stop_sound = door_sound(eng, keys, "stopsnd", door_stop_sound);
        self.lock = LockSounds::from_keys(eng, keys);
        self.health_value = key_str(keys, "healthvalue").map_or(0, atof_byte);
        self.netname = key_str(keys, "netname").unwrap_or("").to_string();
        self.activator = None;

        let passable_flag = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_PASSABLE != 0);
        let Some(base_solid) = door_solid(eng, id, passable_flag) else {
            return false;
        };

        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if let Some(s) = skin {
            v.skin = s;
        } else if self.class == "func_water" && v.skin == 0 {
            v.skin = CONTENTS_WATER as i16;
        }
        if let Some(wh) = wave_height {
            v.scale = wh;
        }
        let special = v.skin != 0 || self.class == "func_water";
        self.is_water = special;
        self.use_only = v.spawnflags & SF_DOOR_USE_ONLY != 0;
        // `CBaseDoor::Spawn` runs `SetMovedir(pev)` before anything else so `angles` are cleared.
        set_movedir(v);
        if special {
            v.spawnflags |= SF_DOOR_ACTUALLY_WATER;
        }
        v.solid = if special { SOLID_NOT } else { base_solid };
        v.movetype = MOVETYPE_PUSH;
        v.velocity = Vec3::ZERO;

        self.pos1 = v.origin;
        self.pos2 = slide_end(v, lip);
        self.start_open = v.spawnflags & SF_DOOR_START_OPEN != 0;
        if self.start_open {
            v.origin = self.pos2;
            self.pos2 = self.pos1;
            self.pos1 = v.origin;
        }
        self.state = DoorState::AtBottom;
        eng.link_entity(id, false);
        true
    }

    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if self.is_water {
            return;
        }
        let Some(v) = eng.ent(id) else {
            return;
        };
        if v.spawnflags & SF_DOOR_USE_ONLY != 0 {
            return;
        }
        if !self.touch_armed || !touch_opens_door(eng, other) {
            return;
        }
        // "If door has master, and it's not ready to trigger, play 'locked' sound".
        if !is_master_triggered(g, eng, &self.master, Some(other)) {
            self.lock.play(g, eng, id, true, false);
        }
        // "If door is somebody's target, then touching does nothing."
        if eng.ent(id).is_none_or(|v| !v.targetname.is_empty()) {
            self.lock.play(g, eng, id, true, false);
            return;
        }
        self.activator = Some(other);
        if self.door_activate(g, eng, id) {
            // "Temporarily disable the touch function, until movement is finished."
            self.touch_armed = false;
        }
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
        // `CBaseDoor::DoorUse` (mp.dll `0x1006F920`): whatever the use type, a door at rest at
        // the bottom (or standing open with `SF_DOOR_NO_AUTO_RETURN`) is activated.
        self.activator = activator;
        let no_auto_return = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0);
        if self.state == DoorState::AtBottom || (no_auto_return && self.state == DoorState::AtTop) {
            self.door_activate(g, eng, id);
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.state {
            DoorState::GoingUp => {
                linear_move_done(eng, id, self.pos2);
                self.hit_top(g, eng, id);
            }
            DoorState::AtTop => {
                self.go_down(g, eng, id);
            }
            DoorState::GoingDown => {
                linear_move_done(eng, id, self.pos1);
                self.hit_bottom(g, eng, id);
            }
            DoorState::AtBottom => {}
        }
    }

    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        // `CBaseDoor::Blocked` (`mp.dll` `0x1006d880`).
        if self.damage != 0.0 {
            crate::entity::take_damage_of(
                g,
                eng,
                other,
                Some(id),
                Some(id),
                self.damage,
                dmg::CRUSH,
            );
        }
        let now = eng.time() as f32;
        if now - self.blocked_time < 0.25 {
            return;
        }
        self.blocked_time = now;
        if self.wait >= 0.0 {
            if self.state == DoorState::GoingDown {
                self.go_up(g, eng, id);
            } else {
                self.go_down(g, eng, id);
            }
        }
        door_block_partners(g, eng, id, self.move_sound);
    }

    fn door_block_partner(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        src: &DoorBlockSource,
    ) -> bool {
        if self.class != "func_door" || self.wait < 0.0 {
            return false;
        }
        if let Some(v) = eng.ent_mut(id)
            && v.velocity == src.velocity
            && v.avelocity == src.velocity
        {
            // "set origin to realign normal doors" (mp.dll compares the partner's avelocity
            // with the blocked door's *velocity*, as `Blocked` has it).
            v.origin = src.origin;
            v.velocity = Vec3::ZERO;
        }
        if self.state == DoorState::GoingDown {
            self.go_up(g, eng, id);
        } else {
            self.go_down(g, eng, id);
        }
        true
    }

    /// `CBaseDoor::Restart` (mp.dll `0x1006f040`): `TS_AT_BOTTOM`, then `DoorGoDown`. An open
    /// door travels back with its sounds; a closed one starts, stops and arrives at once. A touch
    /// opens it again on its way down (`CRotDoor` does not do that).
    fn restart(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.state = DoorState::AtBottom;
        self.go_down(g, eng, id);
        self.touch_armed = !self.use_only;
    }
}

/// Rotating brush door (`func_door_rotating`, `CRotDoor`).
#[derive(Clone)]
pub(crate) struct FuncDoorRotating {
    angle1: Vec3,
    angle2: Vec3,
    open_angles: Vec3,
    axis: Vec3,
    speed: f32,
    wait: f32,
    damage: f32,
    master: String,
    /// `pev->noise1` and `pev->noise2`.
    move_sound: &'static str,
    stop_sound: &'static str,
    lock: LockSounds,
    /// `m_bHealthValue`.
    health_value: u8,
    netname: String,
    /// `m_hActivator`: whom the next swing goes away from.
    activator: Option<EdictId>,
    use_only: bool,
    /// Whether `m_pfnTouch` is `DoorTouch`: off after a touch opened the door until it arrives.
    /// A door opened by a use keeps it on.
    touch_armed: bool,
    oneway: bool,
    start_open: bool,
    state: DoorState,
    /// `CBaseDoor::m_flBlockedTime` (see [`FuncDoor`]).
    blocked_time: f32,
}

impl Default for FuncDoorRotating {
    fn default() -> Self {
        Self {
            angle1: Vec3::ZERO,
            angle2: Vec3::ZERO,
            open_angles: Vec3::ZERO,
            axis: Vec3::Y,
            speed: 100.0,
            wait: 0.0,
            damage: 0.0,
            master: String::new(),
            move_sound: NULL_SOUND,
            stop_sound: NULL_SOUND,
            lock: LockSounds::default(),
            health_value: 0,
            netname: String::new(),
            activator: None,
            use_only: false,
            touch_armed: true,
            oneway: false,
            start_open: false,
            state: DoorState::AtBottom,
            blocked_time: 0.0,
        }
    }
}

impl FuncDoorRotating {
    /// `CBaseDoor::DoorGoUp` of a `func_door_rotating`: swings to `m_vecAngle2 * sign`, the
    /// side picked from where the activator stands (a one-way door, one that turns about
    /// another axis than yaw, or one with no activator swings the plain way).
    fn go_up(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let prev = self.state;
        let mut sign = 1.0;
        if !self.oneway
            && self.axis == Vec3::Y
            && let Some(act) = self.activator.and_then(|a| eng.ent(a)).map(|a| a.origin)
            && let Some(v) = eng.ent(id)
        {
            sign = rotating_swing_sign(v, act, prev == DoorState::GoingDown);
        }
        self.open_angles = self.angle2 * sign;
        let dest = self.open_angles;
        self.move_angles(g, eng, id, dest, DoorState::GoingUp);
    }

    /// `CBaseDoor::DoorGoDown`.
    fn go_down(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let dest = self.angle1;
        self.move_angles(g, eng, id, dest, DoorState::GoingDown);
    }

    /// `CBaseDoor::DoorActivate` (see [`FuncDoor::door_activate`]).
    fn door_activate(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) -> bool {
        if !is_master_triggered(g, eng, &self.master, self.activator) {
            return false;
        }
        let no_auto_return = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0);
        if no_auto_return && self.state == DoorState::AtTop {
            self.go_down(g, eng, id);
        } else {
            give_health(g, eng, self.activator, self.health_value);
            self.lock.play(g, eng, id, false, false);
            self.go_up(g, eng, id);
        }
        true
    }

    /// `if (m_toggle_state == TS_GOING_DOWN) DoorGoUp(); else DoorGoDown();` of
    /// `CBaseDoor::Blocked`, for the rotating door.
    fn reverse_for_block(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.state == DoorState::GoingDown {
            self.go_up(g, eng, id);
        } else {
            self.go_down(g, eng, id);
        }
    }

    /// The sounds by the state the door was in, then the move, which is over at once when
    /// the door already stands that way.
    fn move_angles(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        dest: Vec3,
        target_state: DoorState,
    ) {
        let prev = self.state;
        self.state = target_state;
        start_moving_sound(
            eng,
            id,
            prev,
            target_state == DoorState::GoingUp,
            self.move_sound,
        );
        if angular_move(eng, id, dest, self.speed) {
            if target_state == DoorState::GoingUp {
                self.hit_top(g, eng, id);
            } else {
                self.hit_bottom(g, eng, id);
            }
        }
    }

    /// "in DOOR_WAIT, the door returns after `m_flWait`" (-1: never).
    fn wait_open(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = if self.wait == -1.0 {
                -1.0
            } else {
                v.ltime + f64::from(self.wait)
            };
        }
    }

    /// `CBaseDoor::DoorHitTop`.
    fn hit_top(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        arrived_sounds(eng, id, self.move_sound, self.stop_sound);
        self.state = DoorState::AtTop;
        // "In flip-flop mode, re-instate touch method" (`0x1006e235`).
        if !self.use_only
            && eng
                .ent(id)
                .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0)
        {
            self.touch_armed = true;
        }
        let (no_auto_return, start_open) = eng.ent(id).map_or((false, false), |v| {
            (
                v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0,
                v.spawnflags & SF_DOOR_START_OPEN != 0,
            )
        });
        if !no_auto_return {
            self.wait_open(eng, id);
        }
        let activator = self.activator;
        if !self.netname.is_empty() && start_open {
            let name = self.netname.clone();
            crate::targets::fire_targets(g, eng, &name, activator, Some(id), UseType::Toggle, 0.0);
        }
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
    }

    /// `CBaseDoor::DoorHitBottom`.
    fn hit_bottom(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        arrived_sounds(eng, id, self.move_sound, self.stop_sound);
        self.state = DoorState::AtBottom;
        self.touch_armed = !self.use_only;
        let start_open = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_START_OPEN != 0);
        let activator = self.activator;
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
        if !self.netname.is_empty() && !start_open {
            let name = self.netname.clone();
            crate::targets::fire_targets(g, eng, &name, activator, Some(id), UseType::Toggle, 0.0);
        }
    }
}

impl GameEntity for FuncDoorRotating {
    fn classname(&self) -> &'static str {
        "func_door_rotating"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn object_caps(&self) -> i32 {
        if self.use_only {
            FCAP_ACROSS_TRANSITION | FCAP_IMPULSE_USE
        } else {
            FCAP_ACROSS_TRANSITION
        }
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let passable = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_PASSABLE != 0);
        let Some(solid) = door_solid(eng, id, passable) else {
            return false;
        };
        let distance = key_num(keys, "distance");
        self.damage = key_num(keys, "dmg");
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.speed = door_speed(keys);
        self.wait = key_num(keys, "wait");
        self.move_sound = door_sound(eng, keys, "movesnd", door_move_sound);
        self.stop_sound = door_sound(eng, keys, "stopsnd", door_stop_sound);
        self.lock = LockSounds::from_keys(eng, keys);
        self.health_value = key_str(keys, "healthvalue").map_or(0, atof_byte);
        self.netname = key_str(keys, "netname").unwrap_or("").to_string();
        self.activator = None;

        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        // `CRotDoor` ignores `skin` (`SOLID_BSP` unless `SF_DOOR_PASSABLE`).
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        v.velocity = Vec3::ZERO;
        v.avelocity = Vec3::ZERO;
        self.use_only = v.spawnflags & SF_DOOR_USE_ONLY != 0;
        self.oneway = v.spawnflags & SF_DOOR_ROTATE_ONEWAY != 0;
        self.start_open = v.spawnflags & SF_DOOR_START_OPEN != 0;

        let dir = if v.spawnflags & SF_DOOR_ROTATE_BACKWARDS != 0 {
            -1.0
        } else {
            1.0
        };
        let axis = if v.spawnflags & SF_DOOR_ROTATE_X_AXIS != 0 {
            Vec3::Z // Roll in GoldSrc angle triplet (pitch, yaw, roll)
        } else if v.spawnflags & SF_DOOR_ROTATE_Y_AXIS != 0 {
            Vec3::X // Pitch
        } else {
            Vec3::Y // Yaw
        };
        self.axis = axis;
        self.angle1 = v.angles;
        self.angle2 = self.angle1 + axis * (distance * dir);
        if self.start_open {
            // "swap pos1 and pos2, put door at pos2" (`0x1006F710`), except that the original
            // saves and restores `m_vecAngle1` around it: both positions become the closed one.
            // The door stands open until something moves it, then stays closed.
            v.angles = self.angle2;
            self.angle2 = self.angle1;
        }
        self.open_angles = self.angle2;
        self.state = DoorState::AtBottom;
        eng.link_entity(id, false);
        true
    }

    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if self.use_only {
            return;
        }
        if !self.touch_armed || !touch_opens_door(eng, other) {
            return;
        }
        if !is_master_triggered(g, eng, &self.master, Some(other)) {
            self.lock.play(g, eng, id, true, false);
        }
        if eng.ent(id).is_none_or(|v| !v.targetname.is_empty()) {
            self.lock.play(g, eng, id, true, false);
            return;
        }
        self.activator = Some(other);
        if self.door_activate(g, eng, id) {
            // "Temporarily disable the touch function, until movement is finished."
            self.touch_armed = false;
        }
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
        // `CBaseDoor::DoorUse`.
        self.activator = activator;
        let no_auto_return = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_DOOR_NO_AUTO_RETURN != 0);
        if self.state == DoorState::AtBottom || (no_auto_return && self.state == DoorState::AtTop) {
            self.door_activate(g, eng, id);
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.state {
            DoorState::GoingUp => {
                angular_move_done(eng, id, self.open_angles);
                self.hit_top(g, eng, id);
            }
            DoorState::AtTop => self.go_down(g, eng, id),
            DoorState::GoingDown => {
                angular_move_done(eng, id, self.angle1);
                self.hit_bottom(g, eng, id);
            }
            DoorState::AtBottom => {}
        }
    }

    fn blocked(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        // `CBaseDoor::Blocked` (`mp.dll` `0x1006d880`), shared by `CRotDoor`.
        if self.damage != 0.0 {
            crate::entity::take_damage_of(
                g,
                eng,
                other,
                Some(id),
                Some(id),
                self.damage,
                dmg::CRUSH,
            );
        }
        let now = eng.time() as f32;
        if now - self.blocked_time < 0.25 {
            return;
        }
        self.blocked_time = now;
        if self.wait >= 0.0 {
            self.reverse_for_block(g, eng, id);
        }
        door_block_partners(g, eng, id, self.move_sound);
    }

    fn door_block_partner(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        src: &DoorBlockSource,
    ) -> bool {
        if self.wait < 0.0 {
            return false;
        }
        if let Some(v) = eng.ent_mut(id)
            && v.velocity == src.velocity
            && v.avelocity == src.velocity
        {
            // "set angles to realign rotating doors" (the same comparison as above).
            v.angles = src.angles;
            v.avelocity = Vec3::ZERO;
        }
        self.reverse_for_block(g, eng, id);
        true
    }

    /// `CRotDoor::Restart` (mp.dll `0x1006f0fb`). A door that starts open jumps to its second
    /// position, which then becomes the first one as well, as the original has it.
    fn restart(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.start_open {
            if let Some(v) = eng.ent_mut(id) {
                v.angles = self.angle2;
            }
            self.angle2 = self.angle1;
        }
        self.state = DoorState::AtBottom;
        self.go_down(g, eng, id);
    }
}

/// `momentary_door` (`CMomentaryDoor`, vtable `0x100DDC04`): a door that a
/// `momentary_rot_button` slides (`USE_SET`). It has no `Restart` and no arrival: nothing stops
/// its moving sound.
#[derive(Clone)]
pub(crate) struct MomentaryDoor {
    pos1: Vec3,
    pos2: Vec3,
    /// `m_vecFinalDest`.
    dest: Vec3,
    /// `pev->noise1`.
    move_sound: &'static str,
}

impl Default for MomentaryDoor {
    fn default() -> Self {
        Self {
            pos1: Vec3::ZERO,
            pos2: Vec3::ZERO,
            dest: Vec3::ZERO,
            move_sound: NULL_SOUND,
        }
    }
}

/// `CMomentaryDoor::Precache` (`0x1006EEC0`) knows only the first eight moving sounds.
fn momentary_door_sound(index: u8) -> &'static str {
    if index <= 8 {
        door_move_sound(index)
    } else {
        NULL_SOUND
    }
}

impl GameEntity for MomentaryDoor {
    fn classname(&self) -> &'static str {
        "momentary_door"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn object_caps(&self) -> i32 {
        0
    }

    /// `CMomentaryDoor::Spawn` (`0x1006F540`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let Some(solid) = door_solid(eng, id, false) else {
            return false;
        };
        let lip = key_num(keys, "lip");
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        set_movedir(v);
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        self.pos1 = v.origin;
        self.pos2 = slide_end(v, lip);
        if v.spawnflags & SF_DOOR_START_OPEN != 0 {
            v.origin = self.pos2;
            self.pos2 = self.pos1;
            self.pos1 = v.origin;
        }
        eng.link_entity(id, false);
        self.move_sound = door_sound(eng, keys, "movesnd", momentary_door_sound);
        true
    }

    /// `CMomentaryDoor::Use` (`0x1006F960`): "Momentary buttons will pass down a float in here".
    /// The door is wherever it is told to be a tenth of a second later.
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
        if use_type != UseType::Set {
            return;
        }
        let dest = self.pos1 + (self.pos2 - self.pos1) * value.min(1.0);
        let Some(v) = eng.ent(id) else {
            return;
        };
        // "this entity only thinks when it moves, so if it's thinking, it's in the process of
        // moving"
        let at_rest = v.nextthink < v.ltime || v.nextthink == 0.0;
        let speed = (dest - v.origin).length() * 10.0;
        if speed == 0.0 {
            return;
        }
        if at_rest {
            eng.emit_sound(id, CHAN_STATIC, self.move_sound, 1.0, ATTN_NORM, PITCH_NORM);
        }
        self.dest = dest;
        linear_move(eng, id, dest, speed);
    }

    /// `LinearMoveDone`, with nothing to call (`m_pfnCallWhenMoveDone`).
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        linear_move_done(eng, id, self.dest);
    }
}
