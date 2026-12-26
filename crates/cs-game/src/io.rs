//! Entity I/O (`multi_manager`, `multisource`, `env_global`), `game_*` map rule entities,
//! and `player_weaponstrip` ported from ReGameDLL_CS (`subs.cpp`, `triggers.cpp`, `maprules.cpp`).

use cs_engine::collision::Hull;
use cs_engine::consts::{EF_NODRAW, FL_DUCKING, MOVETYPE_NONE, SOLID_NOT};
use cs_engine::{EdictId, EngineApi, MsgDest};
use cs_proto48::bitbuf::MsgWriter;

use crate::GameState;
use crate::entity::{FCAP_ACROSS_TRANSITION, FCAP_MASTER, GameEntity, UseType, util_remove};
use crate::inventory::remove_all_items;
use crate::menus::atoi;
use crate::messages;
use crate::player::{self, dmg, player_slot};
use crate::rules;
use crate::targets::{fire_targets, is_master_triggered, use_targets};
use crate::triggers::trigger_state;
use crate::world::atof;

const SF_MULTIMAN_THREAD: u32 = 1 << 0;
const SF_MULTIMAN_CLONE: u32 = 1 << 31;

const SF_GLOBAL_SET: u32 = 1 << 0;

/// `FIREONCE` of the `game_*` entities.
const SF_FIREONCE: u32 = 1 << 0;
const SF_GAMECOUNT_RESET: u32 = 1 << 1;

const SF_SCORE_NEGATIVE: u32 = 1 << 0;
const SF_SCORE_TEAM: u32 = 1 << 1;

const SF_TEAMMASTER_ANYTEAM: u32 = 1 << 1;
const SF_TEAMSET_CLEARTEAM: u32 = 1 << 1;

const SF_ENVTEXT_ALLPLAYERS: u32 = 1 << 0;

/// The keys that never reach `CMultiManager::KeyValue`: the engine keeps `classname`, and
/// `EntvarsKeyvalue` takes the names of `gEntvarsDescription` (any case). `delay`, `killtarget`
/// and `master` are not among them: to a manager they are targets like any other key.
pub(crate) const ENTVARS_KEYS: [&str; 86] = [
    "classname",
    "globalname",
    "origin",
    "oldorigin",
    "velocity",
    "basevelocity",
    "movedir",
    "angles",
    "avelocity",
    "punchangle",
    "v_angle",
    "fixangle",
    "idealpitch",
    "pitch_speed",
    "ideal_yaw",
    "yaw_speed",
    "modelindex",
    "model",
    "viewmodel",
    "weaponmodel",
    "absmin",
    "absmax",
    "mins",
    "maxs",
    "size",
    "ltime",
    "nextthink",
    "solid",
    "movetype",
    "skin",
    "body",
    "effects",
    "gravity",
    "friction",
    "light_level",
    "frame",
    "scale",
    "sequence",
    "animtime",
    "framerate",
    "controller",
    "blending",
    "rendermode",
    "renderamt",
    "rendercolor",
    "renderfx",
    "health",
    "frags",
    "weapons",
    "takedamage",
    "deadflag",
    "view_ofs",
    "button",
    "impulse",
    "chain",
    "dmg_inflictor",
    "enemy",
    "aiment",
    "owner",
    "groundentity",
    "spawnflags",
    "flags",
    "colormap",
    "team",
    "max_health",
    "teleport_time",
    "armortype",
    "armorvalue",
    "waterlevel",
    "watertype",
    "target",
    "targetname",
    "netname",
    "message",
    "dmg_take",
    "dmg_save",
    "dmg",
    "dmgtime",
    "noise",
    "noise1",
    "noise2",
    "noise3",
    "speed",
    "air_finished",
    "pain_finished",
    "radsuit_finished",
];

/// `MAX_MULTI_TARGETS`: a manager drops the keys after the sixteenth.
const MAX_MULTI_TARGETS: usize = 16;

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// `multi_manager` (`CMultiManager`, retail mp.dll `ManagerUse` `0x100b3c60`, `ManagerThink`
/// `0x100b3b70`): schedules sorted target activations at per-key delays. A manager that is
/// running ignores `Use` until its last target has fired (retail `SetUse(NULL)`); one with
/// `SF_MULTIMAN_THREAD` clones itself on every use (`SF_MULTIMAN_CLONE` marks the clone), runs the
/// timeline on the clone and the clone removes itself when done. Retail has no loop flag.
#[derive(Default, Clone)]
pub(crate) struct MultiManager {
    entries: Vec<(String, f32)>,
    index: usize,
    /// `m_startTime`, as the `float` it is.
    start_time: f32,
    activator: Option<EdictId>,
    /// A timeline is running (`Use` disabled until it ends).
    active: bool,
}

impl GameEntity for MultiManager {
    fn classname(&self) -> &'static str {
        "multi_manager"
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION
    }

    fn has_target(&self, targetname: &str) -> bool {
        self.entries.iter().any(|(t, _)| t == targetname)
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        let mut entries = Vec::new();
        for (k, v) in keys {
            // `angle` became `angles` in the engine; `wait` is a field of its own.
            if entries.len() == MAX_MULTI_TARGETS
                || k == "wait"
                || k == "angle"
                || ENTVARS_KEYS.iter().any(|s| s.eq_ignore_ascii_case(k))
            {
                continue;
            }
            // `UTIL_StripToken`: `name#1` and `name#2` are two uses of `name`.
            let target = k.split('#').next().unwrap_or(k).to_string();
            entries.push((target, atof(v)));
        }
        entries.sort_by(|a, b| a.1.total_cmp(&b.1));
        self.entries = entries;
        self.index = 0;
        self.active = false;
        self.activator = None;
        true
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
        let spawnflags = eng.ent(id).map_or(0, |v| v.spawnflags);
        // `ShouldClone`: not a clone itself, and `SF_MULTIMAN_THREAD`.
        if spawnflags & SF_MULTIMAN_CLONE == 0 && spawnflags & SF_MULTIMAN_THREAD != 0 {
            if let Some(clone) = self.clone_manager(eng, id) {
                crate::entity::use_entity(g, eng, clone, activator, caller, use_type, value);
            }
            return;
        }
        if self.active {
            return;
        }
        self.active = true;
        self.index = 0;
        self.start_time = eng.time() as f32;
        self.activator = activator;
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = f64::from(self.start_time);
        }
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.active {
            self.fire_due(g, eng, id);
        }
    }
}

impl MultiManager {
    /// `CMultiManager::Clone`: a new entity with a copy of this one's variables (the clone keeps
    /// its own edict), `SF_MULTIMAN_CLONE` set and the same target list.
    fn clone_manager(&self, eng: &mut EngineApi<'_>, id: EdictId) -> Option<EdictId> {
        let vars = eng.ent(id)?.clone();
        let clone = eng.create_entity("multi_manager")?;
        *eng.ent_mut(clone)? = vars;
        eng.ent_mut(clone)?.spawnflags |= SF_MULTIMAN_CLONE;
        crate::entity::attach(
            eng,
            clone,
            Box::new(MultiManager {
                entries: self.entries.clone(),
                ..Default::default()
            }),
        );
        Some(clone)
    }

    fn fire_due(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let elapsed = eng.time() as f32 - self.start_time;
        while self.index < self.entries.len() && elapsed >= self.entries[self.index].1 {
            let target = self.entries[self.index].0.clone();
            self.index += 1;
            fire_targets(
                g,
                eng,
                &target,
                self.activator,
                Some(id),
                UseType::Toggle,
                0.0,
            );
        }
        if self.index < self.entries.len() {
            let next = self.entries[self.index].1 + self.start_time;
            if let Some(v) = eng.ent_mut(id) {
                v.nextthink = f64::from(next);
            }
        } else {
            // All targets fired: allow re-use; a clone is removed.
            self.active = false;
            let is_clone = eng
                .ent(id)
                .is_some_and(|v| v.spawnflags & SF_MULTIMAN_CLONE != 0);
            if let Some(v) = eng.ent_mut(id) {
                v.nextthink = 0.0;
            }
            if is_clone {
                util_remove(eng, id);
            }
        }
    }
}

/// `MS_MAX_TARGETS` of `CMultiSource`.
const MULTISOURCE_MAX_TARGETS: usize = 32;
/// Delay of `CMultiSource::Spawn`'s `Register` think.
const MULTISOURCE_REGISTER_DELAY: f64 = 0.1;

/// `multisource` (`CMultiSource`, retail mp.dll `Register` `0x1005c1a0`, `Use` `0x1005d6a0`):
/// master gate that is triggered once every registered input is on. The inputs are registered
/// 0.1 s after spawn by a think: the entities whose `target` is this one's `targetname`, then the
/// `multi_manager`s that fire it (32 at most). Until then it is not triggered. Its `Restart` is
/// empty in retail: a round restart keeps the inputs' state.
#[derive(Default, Clone)]
pub(crate) struct MultiSource {
    globalstate: String,
    entities: Vec<EdictId>,
    triggered: [bool; MULTISOURCE_MAX_TARGETS],
    /// `SF_MULTI_INIT` cleared by `Register`.
    registered: bool,
}

impl GameEntity for MultiSource {
    fn classname(&self) -> &'static str {
        "multisource"
    }

    fn object_caps(&self) -> i32 {
        FCAP_MASTER
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.globalstate = key_str(keys, "globalstate").unwrap_or("").to_string();
        self.entities.clear();
        self.triggered = [false; MULTISOURCE_MAX_TARGETS];
        self.registered = false;
        let now = eng.time();
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.nextthink = now + MULTISOURCE_REGISTER_DELAY;
        }
        true
    }

    /// `CMultiSource::Register`.
    fn think(&mut self, _g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if self.registered {
            return;
        }
        self.entities.clear();
        let name = eng
            .ent(id)
            .map(|v| v.targetname.clone())
            .unwrap_or_default();
        if !name.is_empty() {
            for other in eng.entity_ids() {
                if self.entities.len() >= MULTISOURCE_MAX_TARGETS {
                    break;
                }
                if other != id
                    && eng.ent(other).is_some_and(|v| v.target == name)
                    && eng.private::<Box<dyn GameEntity>>(other).is_some()
                {
                    self.entities.push(other);
                }
            }
            let mut after = None;
            while let Some(manager) = eng.find_by_classname(after, "multi_manager") {
                after = Some(manager);
                if self.entities.len() >= MULTISOURCE_MAX_TARGETS {
                    break;
                }
                if eng
                    .private::<Box<dyn GameEntity>>(manager)
                    .is_some_and(|e| e.has_target(&name))
                {
                    self.entities.push(manager);
                }
            }
        }
        self.registered = true;
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = 0.0;
        }
    }

    /// `CMultiSource::Use`: a use always toggles the caller's input (retail looks the caller up
    /// in the list; one that is not found toggles the last input, as `i` ends at the count).
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        let total = self.entities.len();
        let mut i = 0;
        if total > 0 {
            loop {
                let hit = Some(self.entities[i]) == caller;
                i += 1;
                if hit || i >= total {
                    break;
                }
            }
        }
        if i >= 1 {
            self.triggered[i - 1] ^= true;
        }
        if self.is_triggered(g, eng, id, activator) {
            // `SUB_UseTargets(NULL, m_globalstate ? USE_ON : USE_TOGGLE, 0)`.
            let use_type = if self.globalstate.is_empty() {
                UseType::Toggle
            } else {
                UseType::On
            };
            use_targets(g, eng, id, None, use_type, 0.0);
        }
    }

    fn is_triggered(
        &self,
        g: &GameState,
        _eng: &EngineApi<'_>,
        _id: EdictId,
        _activator: Option<EdictId>,
    ) -> bool {
        // Still initializing?
        if !self.registered {
            return false;
        }
        if self.triggered[..self.entities.len()].iter().any(|t| !t) {
            return false;
        }
        self.globalstate.is_empty()
            || g.global_states.get(&self.globalstate).copied().unwrap_or(0) == 1
    }
}

/// `env_global` (`CEnvGlobal`): reads/writes persistent named global states in `GameState::global_states`.
#[derive(Default, Clone)]
pub(crate) struct EnvGlobal {
    globalstate: String,
    triggermode: i32,
    initialstate: i32,
    spawn_init_done: bool,
}

impl GameEntity for EnvGlobal {
    fn classname(&self) -> &'static str {
        "env_global"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.globalstate = key_str(keys, "globalstate").unwrap_or("").to_string();
        self.triggermode = key_str(keys, "triggermode").map_or(0, atoi);
        self.initialstate = key_str(keys, "initialstate").map_or(0, atoi);
        if self.globalstate.is_empty() {
            return false;
        }
        let due = eng.time() + 0.05;
        if let Some(v) = eng.ent_mut(id)
            && v.spawnflags & SF_GLOBAL_SET != 0
        {
            v.nextthink = due;
        }
        self.spawn_init_done = false;
        true
    }

    fn think(&mut self, g: &mut GameState, _eng: &mut EngineApi<'_>, _id: EdictId) {
        if !self.spawn_init_done {
            self.spawn_init_done = true;
            g.global_states
                .insert(self.globalstate.clone(), self.initialstate);
        }
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        _value: f32,
    ) {
        let old = g.global_states.get(&self.globalstate).copied().unwrap_or(0);
        if old == 2 {
            return;
        }
        let next = match use_type {
            UseType::Off => 0,
            UseType::On => 1,
            UseType::Set => old,
            UseType::Toggle => match self.triggermode {
                0 => 0,
                1 => 1,
                2 => 2,
                _ => i32::from(old == 0),
            },
        };
        g.global_states.insert(self.globalstate.clone(), next);
        if !eng.ent(id).is_some_and(|v| v.target.is_empty()) {
            use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
        }
    }
}

/// `game_counter` (`CGameCounter`): counts its uses in `pev->frags` and fires its targets when
/// that is `pev->health`.
#[derive(Default, Clone)]
pub(crate) struct GameCounter {
    /// `pev->dmg`: the count it starts with.
    initial_count: f32,
    master: String,
}

impl GameEntity for GameCounter {
    fn classname(&self) -> &'static str {
        "game_counter"
    }

    fn is_delay(&self) -> bool {
        true
    }

    /// `Spawn` (`0x10083680`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        let count = key_str(keys, "frags").map_or(0.0, atof);
        self.initial_count = count.trunc();
        if let Some(v) = eng.ent_mut(id) {
            v.frags = count;
            v.health = key_str(keys, "health").map_or(0.0, atof);
        }
        true
    }

    /// `Use` (`0x100837F0`).
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        match use_type {
            UseType::Set => v.frags = value.trunc(),
            UseType::Off => v.frags -= 1.0,
            UseType::On | UseType::Toggle => v.frags += 1.0,
        }
        if v.frags as i32 != v.health as i32 {
            return;
        }
        let flags = v.spawnflags;
        use_targets(g, eng, id, activator, UseType::Toggle, 0.0);
        if flags & SF_FIREONCE != 0 {
            util_remove(eng, id);
        }
        if flags & SF_GAMECOUNT_RESET != 0
            && let Some(v) = eng.ent_mut(id)
        {
            v.frags = self.initial_count;
        }
    }
}

/// `game_counter_set` (`CGameCounterSet`): sets its `game_counter`s (`USE_SET`) to
/// `pev->frags`.
#[derive(Default, Clone)]
pub(crate) struct GameCounterSet {
    master: String,
    set_value: f32,
}

impl GameEntity for GameCounterSet {
    fn classname(&self) -> &'static str {
        "game_counter_set"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.set_value = key_str(keys, "frags").map_or(0.0, atof);
        true
    }

    /// `Use` (`0x100838E0`).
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
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        use_targets(g, eng, id, activator, UseType::Set, self.set_value);
        remove_on_fire(eng, id, SF_FIREONCE);
    }
}

/// `game_end` (`CGameEnd`): ends the current match and enters intermission.
#[derive(Default, Clone)]
pub(crate) struct GameEnd {
    master: String,
}

impl GameEntity for GameEnd {
    fn classname(&self) -> &'static str {
        "game_end"
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        _id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        _use_type: UseType,
        _value: f32,
    ) {
        if is_master_triggered(g, eng, &self.master, activator) {
            rules::go_to_intermission(g, eng);
        }
    }
}

/// `game_player_hurt` (`CGamePlayerHurt`): hurts the player who uses it by `pev->dmg`, or heals
/// one with a negative `dmg`.
#[derive(Default, Clone)]
pub(crate) struct GamePlayerHurt {
    master: String,
    damage: f32,
}

impl GameEntity for GamePlayerHurt {
    fn classname(&self) -> &'static str {
        "game_player_hurt"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.damage = key_str(keys, "dmg").map_or(0.0, atof);
        true
    }

    /// `Use` (`0x10083980`).
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        if let Some(slot) = activator.and_then(|a| player_slot(g, eng, a)) {
            let (slot, me) = (slot as u8, Some(id));
            if self.damage >= 0.0 {
                player::take_damage(g, eng, slot, me, me, self.damage, dmg::GENERIC);
            } else {
                player::take_health(g, eng, slot, -self.damage, dmg::GENERIC);
            }
        }
        use_targets(g, eng, id, activator, use_type, value);
        remove_on_fire(eng, id, SF_FIREONCE);
    }
}

/// Removes a `game_*` entity after its use when `flag` (its `FIREONCE`) is set.
fn remove_on_fire(eng: &mut EngineApi<'_>, id: EdictId, flag: u32) {
    if eng.ent(id).is_some_and(|v| v.spawnflags & flag != 0) {
        util_remove(eng, id);
    }
}

/// `game_player_team` (`CGamePlayerTeam`, `Use` `0x10083A20`): asks the game rules to move the
/// player to the team of a `game_team_master`. `CHalfLifeMultiplay::ChangePlayerTeam`
/// (`0x1005AAF0`) is empty, so nothing but its own removal is left of it.
#[derive(Default, Clone)]
pub(crate) struct GamePlayerTeam {
    master: String,
}

impl GameEntity for GamePlayerTeam {
    fn classname(&self) -> &'static str {
        "game_player_team"
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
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
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        remove_on_fire(eng, id, SF_FIREONCE);
    }
}

/// `game_score` (`CGameScore`): adds `points` to the score of the player who uses it, or to those
/// of the other players of the team.
#[derive(Default, Clone)]
pub(crate) struct GameScore {
    master: String,
    points: i32,
}

impl GameEntity for GameScore {
    fn classname(&self) -> &'static str {
        "game_score"
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.points = key_str(keys, "points").map_or(0, atoi);
        true
    }

    /// `Use` (`0x10083CA0`), with `CBasePlayer::AddPoints` (`0x10094070`) and `AddPointsToTeam`
    /// (`0x10094140`), which leaves out the player itself.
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
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        let Some(user) = activator.and_then(|a| player_slot(g, eng, a)) else {
            return;
        };
        let flags = eng.ent(id).map_or(0, |v| v.spawnflags);
        let team = g.players[user].as_ref().map(|p| p.team);
        for slot in 0..g.players.len() {
            let wanted = if flags & SF_SCORE_TEAM != 0 {
                slot != user && g.players[slot].as_ref().map(|p| p.team) == team
            } else {
                slot == user
            };
            let edict = eng.client_edict(slot as u8).index;
            let Some(p) = g.players[slot].as_mut().filter(|_| wanted) else {
                continue;
            };
            let mut points = self.points;
            if points < 0 && flags & SF_SCORE_NEGATIVE == 0 {
                // "Can't go more negative": a score below 0 stays, any other stops at 0.
                if p.frags < 0 {
                    continue;
                }
                points = points.max(-p.frags);
            }
            p.frags += points;
            messages::score_info(eng, edict, p);
        }
    }
}

/// `game_team_master` (`CGameTeamMaster`). It was made to compare the team of its activator with
/// `teamindex`, but `UTIL_TeamsMatch` (`0x100B98A0`) says yes to everybody when the game rules
/// are not `IsTeamplay`, and those of Counter-Strike never are: it only asks for an activator.
#[derive(Default, Clone)]
pub(crate) struct GameTeamMaster {
    master: String,
    team_index: i32,
    trigger_type: UseType,
}

impl GameEntity for GameTeamMaster {
    fn classname(&self) -> &'static str {
        "game_team_master"
    }

    fn object_caps(&self) -> i32 {
        FCAP_ACROSS_TRANSITION | FCAP_MASTER
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.team_index = key_str(keys, "teamindex").map_or(0, atoi);
        self.trigger_type = trigger_state(keys);
        true
    }

    /// `Use` (`0x10083D10`).
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        if use_type == UseType::Set {
            // `CHalfLifeMultiplay::GetTeamIndex` knows no team: -1 for any value.
            self.team_index = -1;
        } else if self.is_triggered(g, eng, id, activator) {
            use_targets(g, eng, id, activator, self.trigger_type, value);
            remove_on_fire(eng, id, SF_FIREONCE);
        }
    }

    /// `IsTriggered` (`0x10082D20`).
    fn is_triggered(
        &self,
        _g: &GameState,
        eng: &EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
    ) -> bool {
        let any_team = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_TEAMMASTER_ANYTEAM != 0);
        (self.team_index < 0 && any_team) || activator.is_some()
    }
}

/// `game_team_set` (`CGameTeamSet`): uses its targets with `USE_SET`: 0 for the team of the
/// activator, -1 to clear it.
#[derive(Default, Clone)]
pub(crate) struct GameTeamSet {
    master: String,
}

impl GameEntity for GameTeamSet {
    fn classname(&self) -> &'static str {
        "game_team_set"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        true
    }

    /// `Use` (`0x10083DF0`).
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
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        let clear = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_TEAMSET_CLEARTEAM != 0);
        let value = if clear { -1.0 } else { 0.0 };
        use_targets(g, eng, id, activator, UseType::Set, value);
        remove_on_fire(eng, id, SF_FIREONCE);
    }
}

/// `game_text` (`CGameText`): emits `TE_TEXTMESSAGE` (`te_type = 29`) to activator or all clients.
#[derive(Default, Clone)]
pub(crate) struct GameText {
    master: String,
    message: String,
    channel: u8,
    x: f32,
    y: f32,
    effect: i32,
    color1: [u8; 4],
    color2: [u8; 4],
    fadein: f32,
    fadeout: f32,
    holdtime: f32,
    fxtime: f32,
}

impl GameEntity for GameText {
    fn classname(&self) -> &'static str {
        "game_text"
    }

    fn spawn(&mut self, _eng: &mut EngineApi<'_>, _id: EdictId, keys: &[(String, String)]) -> bool {
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.message = key_str(keys, "message").unwrap_or("").to_string();
        self.channel = key_str(keys, "channel").map_or(0, atoi) as u8;
        let num = |key: &str| key_str(keys, key).map_or(0.0, atof);
        self.x = num("x");
        self.y = num("y");
        self.effect = key_str(keys, "effect").map_or(0, atoi);
        self.color1 = key_str(keys, "color").map_or([0; 4], parse_color);
        self.color2 = key_str(keys, "color2").map_or([0; 4], parse_color);
        self.fadein = num("fadein");
        self.fadeout = num("fadeout");
        self.holdtime = num("holdtime");
        self.fxtime = num("fxtime");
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
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        let all = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_ENVTEXT_ALLPLAYERS != 0);
        let dest = if all {
            MsgDest::All
        } else if let Some(slot) = activator.and_then(|a| player_slot(g, eng, a)) {
            MsgDest::One(slot as u8)
        } else {
            return;
        };
        // `UTIL_HudMessage` (`0x100B86D0`): fixed point, cut off.
        let position = |v: f32| (v * 8192.0) as i16;
        let seconds = |v: f32| (v * 256.0) as u16;
        let mut w = MsgWriter::new();
        w.write_u8(self.channel);
        w.write_i16(position(self.x));
        w.write_i16(position(self.y));
        w.write_u8(self.effect as u8);
        w.write_bytes(&self.color1);
        w.write_bytes(&self.color2);
        w.write_u16(seconds(self.fadein));
        w.write_u16(seconds(self.fadeout));
        w.write_u16(seconds(self.holdtime));
        if self.effect == 2 {
            w.write_u16(seconds(self.fxtime));
        }
        w.write_str(&self.message);
        eng.temp_entity(dest, 29, &w.into_bytes());
    }
}

/// `UTIL_StringToIntArray(4)` cut to bytes: the numbers between single spaces.
fn parse_color(text: &str) -> [u8; 4] {
    let mut numbers = text.split(' ').map(|n| atoi(n) as u8);
    std::array::from_fn(|_| numbers.next().unwrap_or(0))
}

/// `game_zone_player` (`CGamePlayerZone`): sorts every player by being in its brush or not.
#[derive(Default, Clone)]
pub(crate) struct GameZonePlayer {
    master: String,
    in_target: String,
    out_target: String,
    in_count: String,
    out_count: String,
}

impl GameEntity for GameZonePlayer {
    fn classname(&self) -> &'static str {
        "game_zone_player"
    }

    /// `KeyValue` (`0x10082E30`) and `Spawn` (`0x10083730`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let text = |key: &str| key_str(keys, key).unwrap_or("").to_string();
        self.master = text("master");
        self.in_target = text("intarget");
        self.out_target = text("outtarget");
        self.in_count = text("incount");
        self.out_count = text("outcount");
        if let Some(model) = eng.ent(id).map(|v| v.model.clone()) {
            eng.set_model(id, &model);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.solid = SOLID_NOT;
            v.movetype = MOVETYPE_NONE;
            v.effects = EF_NODRAW;
        }
        true
    }

    /// `Use` (`0x10083B40`).
    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: UseType,
        value: f32,
    ) {
        if !is_master_triggered(g, eng, &self.master, activator) {
            return;
        }
        let (mut inside, mut outside) = (0, 0);
        for slot in 0..eng.max_clients() {
            if g.players[usize::from(slot)].is_none() {
                continue;
            }
            let player = eng.client_edict(slot);
            let Some(v) = eng.ent(player) else {
                continue;
            };
            let hull = if v.flags & FL_DUCKING != 0 {
                Hull::Crouched
            } else {
                Hull::Standing
            };
            let is_in = eng.trace_entity(id, v.origin, v.origin, hull);
            let target = if is_in.trace.start_solid {
                inside += 1;
                &self.in_target
            } else {
                outside += 1;
                &self.out_target
            };
            if !target.is_empty() {
                fire_targets(g, eng, target, Some(player), activator, use_type, value);
            }
        }
        for (target, count) in [(&self.in_count, inside), (&self.out_count, outside)] {
            if !target.is_empty() {
                let (me, count) = (Some(id), count as f32);
                fire_targets(g, eng, target, activator, me, UseType::Set, count);
            }
        }
    }
}

/// `player_weaponstrip` (`CStripWeapons`): strips all carried weapons from the activating player.
#[derive(Default, Clone)]
pub(crate) struct PlayerWeaponStrip;

impl GameEntity for PlayerWeaponStrip {
    fn classname(&self) -> &'static str {
        "player_weaponstrip"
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
        let Some(act) = activator else {
            return;
        };
        if let Some(slot) = player_slot(g, eng, act) {
            remove_all_items(g, eng, slot as u8, false);
        }
        let _ = util_remove;
        let _ = id;
    }
}
