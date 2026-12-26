//! Buttons, ported from mp.dll: `func_button` (`CBaseButton`), `func_rot_button` (`CRotButton`),
//! `momentary_rot_button` (`CMomentaryRotButton`) and `button_target` (`CButtonTarget`).
//!
//! None of them has a `Restart` (their vtable slot 2 is `SUB_DoNothing`, and `CleanUpMap` does
//! not name them): a button keeps its state across a round.

use cs_engine::consts::{MOVETYPE_PUSH, SOLID_BBOX, SOLID_BSP, SOLID_NOT};
use cs_engine::{EdictId, EngineApi};
use glam::Vec3;

use crate::GameState;
use crate::doors::{LockSounds, slide_end};
use crate::entity::{FCAP_CONTINUOUS_USE, FCAP_IMPULSE_USE, GameEntity, UseType, with_entity};
use crate::menus::atoi;
use crate::player::{ATTN_NORM, CHAN_VOICE, PITCH_NORM, player_slot};
use crate::targets::{find_by_targetname, fire_targets, is_master_triggered, use_targets};
use crate::toggle::{
    angular_move, angular_move_done, axis_delta, axis_dir, linear_move, linear_move_done,
};
use crate::world::{atof, brush_model_number, set_movedir};

const SF_BUTTON_DONTMOVE: u32 = 1 << 0;
const SF_BUTTON_TOGGLE: u32 = 1 << 5;
const SF_BUTTON_SPARK_IF_OFF: u32 = 1 << 6;
const SF_BUTTON_TOUCH_ONLY: u32 = 1 << 8;

const SF_ROTBUTTON_NOTSOLID: u32 = 1 << 0;
const SF_ROTBUTTON_BACKWARDS: u32 = 1 << 1;

const SF_MOMENTARY_DOOR: u32 = 1 << 0;
const SF_MOMENTARY_AUTO_RETURN: u32 = 1 << 4;

const SF_BTARGET_USE: u32 = 1 << 0;
const SF_BTARGET_ON: u32 = 1 << 1;

/// `ButtonSound(sound)` (mp.dll `0x1005B1C0`).
pub(crate) fn button_sound(index: i32) -> &'static str {
    match index {
        0 => "common/null.wav",
        1 => "buttons/button1.wav",
        2 => "buttons/button2.wav",
        3 => "buttons/button3.wav",
        4 => "buttons/button4.wav",
        5 => "buttons/button5.wav",
        6 => "buttons/button6.wav",
        7 => "buttons/button7.wav",
        8 => "buttons/button8.wav",
        10 => "buttons/button10.wav",
        11 => "buttons/button11.wav",
        12 => "buttons/latchlocked1.wav",
        13 => "buttons/latchunlocked1.wav",
        14 => "buttons/lightswitch2.wav",
        21 => "buttons/lever1.wav",
        22 => "buttons/lever2.wav",
        23 => "buttons/lever3.wav",
        24 => "buttons/lever4.wav",
        25 => "buttons/lever5.wav",
        _ => "buttons/button9.wav",
    }
}

/// `pev->noise` of the `sounds` key, precached.
fn precache_button_sound(eng: &mut EngineApi<'_>, keys: &[(String, String)]) -> &'static str {
    let sample = button_sound(key_str(keys, "sounds").map_or(0, atoi));
    let _ = eng.precache_sound(sample);
    sample
}

fn key_str<'a>(keys: &'a [(String, String)], name: &str) -> Option<&'a str> {
    keys.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// A number key; 0 without one, as the zeroed object has it.
fn key_num(keys: &[(String, String)], name: &str) -> f32 {
    key_str(keys, name).map_or(0.0, atof)
}

fn button_solid(eng: &EngineApi<'_>, id: EdictId, not_solid: bool) -> Option<u8> {
    let v = eng.ent(id)?;
    if brush_model_number(&v.model).is_some() {
        Some(if not_solid { SOLID_NOT } else { SOLID_BSP })
    } else if !eng.has_world_collision() || (v.maxs - v.mins).length_squared() > 0.0 {
        Some(if not_solid { SOLID_NOT } else { SOLID_BBOX })
    } else {
        None
    }
}

/// `m_toggle_state`: `Bottom` is a button that is out, `Top` one that is pressed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    Top,
    #[default]
    Bottom,
    GoingUp,
    GoingDown,
}

/// `m_pfnThink` of a button. The move ends in `TriggerAndWait` or `ButtonBackHome`
/// (`m_pfnCallWhenMoveDone`), which its direction ([`State`]) tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Think {
    #[default]
    None,
    /// `ButtonSpark`.
    Spark,
    /// `LinearMoveDone` / `AngularMoveDone`.
    MoveDone,
    /// `ButtonReturn`.
    Return,
}

/// `func_button` and `func_rot_button`: `CBaseButton` (vtable `0x100DA870`) and `CRotButton`
/// (`0x100DADCC`), which only spawns differently.
#[derive(Clone)]
pub(crate) struct Button {
    class: &'static str,
    /// Where it is out and where it is pressed in: origins, or angles with [`Self::rotating`].
    home: Vec3,
    pressed: Vec3,
    speed: f32,
    /// `m_flWait`.
    wait: f32,
    /// `pev->takedamage`: the map gave it health.
    damageable: bool,
    master: String,
    /// `pev->noise`.
    sound: &'static str,
    lock: LockSounds,
    /// `m_fStayPushed`: `wait` is -1.
    stay_pushed: bool,
    /// `m_fRotating`.
    rotating: bool,
    state: State,
    think: Think,
    /// Whether `m_pfnTouch` is `ButtonTouch`.
    touch_armed: bool,
    /// Whether `m_pfnUse` is `ButtonUse`: a button to be touched cannot be used.
    usable: bool,
    /// `m_hActivator`.
    activator: Option<EdictId>,
}

impl Button {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            home: Vec3::ZERO,
            pressed: Vec3::ZERO,
            speed: 40.0,
            wait: 1.0,
            damageable: false,
            master: String::new(),
            sound: "common/null.wav",
            lock: LockSounds::default(),
            stay_pushed: false,
            rotating: class == "func_rot_button",
            state: State::Bottom,
            think: Think::None,
            touch_armed: false,
            usable: false,
            activator: None,
        }
    }

    fn flags(eng: &EngineApi<'_>, id: EdictId) -> u32 {
        eng.ent(id).map_or(0, |v| v.spawnflags)
    }

    fn play_sound(&self, eng: &mut EngineApi<'_>, id: EdictId) {
        eng.emit_sound(id, CHAN_VOICE, self.sound, 1.0, ATTN_NORM, PITCH_NORM);
    }

    /// `LinearMove` or `AngularMove`; `true` when the button already stands there.
    fn go(&mut self, eng: &mut EngineApi<'_>, id: EdictId, dest: Vec3) -> bool {
        self.think = Think::MoveDone;
        if self.rotating {
            angular_move(eng, id, dest, self.speed)
        } else {
            linear_move(eng, id, dest, self.speed)
        }
    }

    /// `ButtonActivate` (`0x1005AEC0`): its sound, the locked or unlocked sound, and off it goes.
    /// The targets wait until it is in.
    fn activate_button(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.play_sound(eng, id);
        if !is_master_triggered(g, eng, &self.master, self.activator) {
            self.lock.play(g, eng, id, true, true);
            return;
        }
        self.lock.play(g, eng, id, false, true);
        if !self.rotating {
            crate::kz::on_func_button_press(g, eng, id, self.activator);
        }
        self.state = State::GoingUp;
        let dest = self.pressed;
        if self.go(eng, id, dest) {
            self.trigger_and_wait(g, eng, id);
        }
    }

    /// `TriggerAndWait` (`0x1005D0A0`): the button is in; it fires its targets, and returns after
    /// `m_flWait` unless it stays pushed or toggles. A master that no longer agrees leaves it
    /// stuck there, as in the original.
    fn trigger_and_wait(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        if !is_master_triggered(g, eng, &self.master, self.activator) {
            return;
        }
        self.state = State::Top;
        let flags = Self::flags(eng, id);
        if self.stay_pushed || flags & SF_BUTTON_TOGGLE != 0 {
            self.touch_armed = flags & SF_BUTTON_TOUCH_ONLY != 0;
        } else {
            self.think = Think::Return;
            if let Some(v) = eng.ent_mut(id) {
                v.nextthink = v.ltime + f64::from(self.wait);
            }
        }
        if let Some(v) = eng.ent_mut(id) {
            v.frame = 1.0;
        }
        use_targets(g, eng, id, self.activator, UseType::Toggle, 0.0);
    }

    /// `ButtonReturn` (`0x1005B120`).
    fn button_return(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.state = State::GoingDown;
        let dest = self.home;
        if self.go(eng, id, dest) {
            self.back_home(g, eng, id);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.frame = 0.0;
        }
    }

    /// `ButtonBackHome` (`0x1005AFC0`): a toggle button fires its targets again, and every
    /// `multisource` among the targets is used by any button that is out again (which takes back
    /// what the press told it).
    fn back_home(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        self.state = State::Bottom;
        if Self::flags(eng, id) & SF_BUTTON_TOGGLE != 0 {
            use_targets(g, eng, id, self.activator, UseType::Toggle, 0.0);
        }
        let target = eng.ent(id).map_or(String::new(), |v| v.target.clone());
        let mut found = None;
        while let Some(t) = find_by_targetname(eng, found, &target) {
            found = Some(t);
            if eng.ent(t).is_some_and(|v| v.classname == "multisource") {
                let activator = self.activator;
                with_entity(g, eng, t, |entity, g, eng| {
                    entity.use_(g, eng, t, activator, Some(id), UseType::Toggle, 0.0);
                });
            }
        }
        let flags = Self::flags(eng, id);
        self.touch_armed = flags & SF_BUTTON_TOUCH_ONLY != 0;
        if flags & SF_BUTTON_SPARK_IF_OFF != 0 {
            self.think = Think::Spark;
            self.think_at(eng, id, 0.5);
        }
    }

    /// `pev->nextthink = gpGlobals->time + delay`: the sparks go by the server's clock although
    /// the button thinks on its own.
    fn think_at(&self, eng: &mut EngineApi<'_>, id: EdictId, delay: f32) {
        let due = eng.time() + f64::from(delay);
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = due;
        }
    }

    /// `ButtonResponseToTouch`: whether the button may be activated now (`Some(false)`) or sent
    /// back (`Some(true)`, a toggle button that is in).
    fn response(&self, eng: &EngineApi<'_>, id: EdictId) -> Option<bool> {
        match self.state {
            State::GoingUp | State::GoingDown => None,
            State::Bottom => Some(false),
            State::Top => {
                (!self.stay_pushed && Self::flags(eng, id) & SF_BUTTON_TOGGLE != 0).then_some(true)
            }
        }
    }
}

impl GameEntity for Button {
    fn classname(&self) -> &'static str {
        self.class
    }

    fn is_delay(&self) -> bool {
        true
    }

    /// `CBaseButton::ObjectCaps` (`0x1005BDA0`): a button to be shot offers no use.
    fn object_caps(&self) -> i32 {
        if self.damageable { 0 } else { FCAP_IMPULSE_USE }
    }

    fn takes_damage(&self) -> bool {
        self.damageable
    }

    /// `CBaseButton::Spawn` (`0x1005C6D0`) and `CRotButton::Spawn` (`0x1005CD40`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let flags = Self::flags(eng, id);
        let not_solid = self.rotating && flags & SF_ROTBUTTON_NOTSOLID != 0;
        let Some(solid) = button_solid(eng, id, not_solid) else {
            return false;
        };
        // 0 counts as no key.
        let or = |v: f32, default: f32| if v == 0.0 { default } else { v };
        self.speed = or(key_num(keys, "speed"), 40.0);
        self.wait = or(key_num(keys, "wait"), 1.0);
        self.master = key_str(keys, "master").unwrap_or("").to_string();
        self.sound = precache_button_sound(eng, keys);
        if !self.rotating {
            // `CBaseButton::Precache` (`0x1005BEB0`), which `CRotButton::Spawn` never calls: a
            // rotating button has no locked or unlocked sound.
            if flags & SF_BUTTON_SPARK_IF_OFF != 0 {
                for sample in crate::env::SPARK_SOUNDS {
                    let _ = eng.precache_sound(sample);
                }
            }
            self.lock = LockSounds::from_keys(eng, keys);
            if flags & SF_BUTTON_SPARK_IF_OFF != 0 {
                // "this button should spark in OFF state"
                self.think = Think::Spark;
                self.think_at(eng, id, 0.5);
            }
        }
        let health = key_num(keys, "health");
        self.damageable = health > 0.0;
        let lip = or(key_num(keys, "lip"), 4.0);
        let distance = key_num(keys, "distance");
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.health = health;
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        if self.rotating {
            v.movedir = axis_dir(flags);
            if flags & SF_ROTBUTTON_BACKWARDS != 0 {
                v.movedir = -v.movedir;
            }
            self.home = v.angles;
            self.pressed = v.angles + v.movedir * distance;
        } else {
            set_movedir(v);
            self.home = v.origin;
            self.pressed = slide_end(v, lip);
            // "Is this a non-moving button?"
            if (self.pressed - self.home).length() < 1.0 || flags & SF_BUTTON_DONTMOVE != 0 {
                self.pressed = self.home;
            }
        }
        self.state = State::Bottom;
        self.stay_pushed = self.wait == -1.0;
        self.touch_armed = flags & SF_BUTTON_TOUCH_ONLY != 0;
        self.usable = !self.touch_armed;
        eng.link_entity(id, false);
        true
    }

    /// `ButtonTouch` (`0x1005B340`): only a player presses it, and it is not touched again before
    /// it has arrived.
    fn touch(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, other: EdictId) {
        if !self.touch_armed || player_slot(g, eng, other).is_none() {
            return;
        }
        self.activator = Some(other);
        let Some(back) = self.response(eng, id) else {
            return;
        };
        if !is_master_triggered(g, eng, &self.master, Some(other)) {
            self.lock.play(g, eng, id, true, true);
            return;
        }
        self.touch_armed = false;
        if back {
            self.play_sound(eng, id);
            use_targets(g, eng, id, self.activator, UseType::Toggle, 0.0);
            self.button_return(g, eng, id);
        } else {
            self.activate_button(g, eng, id);
        }
    }

    /// `ButtonUse` (`0x1005B4B0`): a toggle button that is in goes back without firing (it does
    /// so once it is out, `ButtonBackHome`).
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
        if !self.usable || matches!(self.state, State::GoingUp | State::GoingDown) {
            return;
        }
        self.activator = activator;
        match self.response(eng, id) {
            Some(true) => {
                self.play_sound(eng, id);
                self.button_return(g, eng, id);
            }
            Some(false) => self.activate_button(g, eng, id),
            None => {}
        }
    }

    /// `CBaseButton::TakeDamage` (`0x1005CF20`): any hit presses it; the health never goes down.
    fn take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _inflictor: Option<EdictId>,
        attacker: Option<EdictId>,
        _damage: f32,
        _bits: u32,
    ) -> bool {
        let Some(back) = self.response(eng, id) else {
            return false;
        };
        self.touch_armed = false;
        self.activator = attacker;
        if attacker.is_none() {
            return false;
        }
        if back {
            self.play_sound(eng, id);
            self.button_return(g, eng, id);
        } else {
            self.activate_button(g, eng, id);
        }
        false
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.think {
            Think::None => {}
            // `ButtonSpark` (`0x1005B2D0`).
            Think::Spark => {
                let delay = 0.1 + crate::bullets::random_float(g, 0.0, 1.5);
                self.think_at(eng, id, delay);
                crate::env::do_spark(g, eng, id);
            }
            Think::Return => self.button_return(g, eng, id),
            Think::MoveDone => {
                let up = self.state == State::GoingUp;
                let dest = if up { self.pressed } else { self.home };
                if self.rotating {
                    angular_move_done(eng, id, dest);
                } else {
                    linear_move_done(eng, id, dest);
                }
                if up {
                    self.trigger_and_wait(g, eng, id);
                } else {
                    self.back_home(g, eng, id);
                }
            }
        }
    }
}

/// `m_pfnThink` of a `momentary_rot_button`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MomentaryThink {
    #[default]
    None,
    Off,
    Return,
}

/// `momentary_rot_button` (`CMomentaryRotButton`, vtable `0x100DAEBC`): a wheel that turns while
/// it is used, one way and at the next use the other, and tells its targets how far it is
/// (`USE_SET`). Every wheel with the same `target` turns along.
#[derive(Default, Clone)]
pub(crate) struct MomentaryRotButton {
    /// `m_start` and `m_end` (angles).
    start: Vec3,
    end: Vec3,
    /// `m_flMoveDistance`, never negative after `Spawn`.
    distance: f32,
    speed: f32,
    /// `m_returnSpeed`.
    return_speed: f32,
    /// `m_direction`.
    direction: f32,
    /// `m_lastUsed`: it turns since the last think.
    last_used: bool,
    think: MomentaryThink,
    /// `pev->noise`.
    sound: &'static str,
    /// `SF_MOMENTARY_DOOR`: solid, and nobody can use it.
    door: bool,
}

impl MomentaryRotButton {
    /// `CBaseToggle::AxisDelta(pev->spawnflags, pev->angles, m_start) / m_flMoveDistance`.
    fn fraction(&self, eng: &EngineApi<'_>, id: EdictId) -> f32 {
        eng.ent(id).map_or(0.0, |v| {
            axis_delta(v.spawnflags, v.angles, self.start) / self.distance
        })
    }

    /// `UpdateAllButtons(value, start)` (`0x1005D160`): every `momentary_rot_button` with this
    /// one's `target`, itself among them. One without a target finds none and stands still.
    fn update_all(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        value: f32,
        start: bool,
    ) {
        let Some(target) = eng.ent(id).map(|v| v.target.clone()) else {
            return;
        };
        if target.is_empty() {
            return;
        }
        for other in eng.entity_ids() {
            if !eng
                .ent(other)
                .is_some_and(|v| v.target == target && v.classname == "momentary_rot_button")
            {
                continue;
            }
            if other == id {
                self.momentary_update(eng, id, value, start);
            } else {
                with_entity(g, eng, other, |entity, _, eng| {
                    entity.momentary_update(eng, other, value, start);
                });
            }
        }
    }

    /// `UpdateTarget(value)` (`0x1005D480`).
    fn update_target(g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId, value: f32) {
        let target = eng.ent(id).map_or(String::new(), |v| v.target.clone());
        fire_targets(g, eng, &target, Some(id), Some(id), UseType::Set, value);
    }
}

impl GameEntity for MomentaryRotButton {
    fn classname(&self) -> &'static str {
        "momentary_rot_button"
    }

    fn is_delay(&self) -> bool {
        true
    }

    fn object_caps(&self) -> i32 {
        if self.door { 0 } else { FCAP_CONTINUOUS_USE }
    }

    /// `CMomentaryRotButton::Spawn` (`0x1005CB60`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        self.door = Button::flags(eng, id) & SF_MOMENTARY_DOOR != 0;
        let Some(solid) = button_solid(eng, id, !self.door) else {
            return false;
        };
        self.speed = key_num(keys, "speed");
        if self.speed == 0.0 {
            self.speed = 100.0;
        }
        self.return_speed = key_num(keys, "returnspeed");
        self.distance = key_num(keys, "distance");
        self.last_used = false;
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.movedir = axis_dir(v.spawnflags);
        let far = v.angles + v.movedir * self.distance;
        if self.distance < 0.0 {
            self.start = far;
            self.end = v.angles;
            // "This will toggle to -1 on the first use()"
            self.direction = 1.0;
            self.distance = -self.distance;
        } else {
            self.start = v.angles;
            self.end = far;
            // "This will toggle to +1 on the first use()"
            self.direction = -1.0;
        }
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        self.sound = precache_button_sound(eng, keys);
        eng.link_entity(id, false);
        true
    }

    /// `CMomentaryRotButton::Use` (`0x1005D620`), every frame the use key is held.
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
        let value = self.fraction(eng, id);
        self.update_all(g, eng, id, value, true);
        Self::update_target(g, eng, id, value);
    }

    /// `UpdateSelf(value)` (`start`) and `UpdateSelfReturn(value)`, both inlined in `0x1005D160`.
    fn momentary_update(&mut self, eng: &mut EngineApi<'_>, id: EdictId, value: f32, start: bool) {
        let (from, to, speed) = (self.start, self.end, self.speed);
        if !start {
            let Some(v) = eng.ent_mut(id) else {
                return;
            };
            if value > 0.0 {
                v.avelocity = v.movedir * -self.return_speed;
                v.nextthink = v.ltime + 0.1;
            } else {
                v.avelocity = Vec3::ZERO;
                v.angles = from;
                v.nextthink = -1.0;
                self.think = MomentaryThink::None;
            }
            return;
        }
        let first = !self.last_used;
        if first {
            self.direction = -self.direction;
        }
        self.last_used = true;
        let direction = self.direction;
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.nextthink = v.ltime + 0.1;
        // "This button is at the end of its travel."
        if direction > 0.0 && value >= 1.0 {
            v.avelocity = Vec3::ZERO;
            v.angles = to;
            return;
        }
        if direction < 0.0 && value <= 0.0 {
            v.avelocity = Vec3::ZERO;
            v.angles = from;
            return;
        }
        if first {
            eng.emit_sound(id, CHAN_VOICE, self.sound, 1.0, ATTN_NORM, PITCH_NORM);
        }
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = v.nextthink.max(v.ltime) + 0.1;
            v.avelocity = v.movedir * (direction * speed);
        }
        self.think = MomentaryThink::Off;
    }

    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        match self.think {
            MomentaryThink::None => {}
            // `Off` (`0x1005BE20`).
            MomentaryThink::Off => {
                self.last_used = false;
                let returns = Button::flags(eng, id) & SF_MOMENTARY_AUTO_RETURN != 0
                    && self.return_speed > 0.0;
                let Some(v) = eng.ent_mut(id) else {
                    return;
                };
                v.avelocity = Vec3::ZERO;
                self.think = if returns {
                    v.nextthink = v.ltime + 0.1;
                    self.direction = -1.0;
                    MomentaryThink::Return
                } else {
                    MomentaryThink::None
                };
            }
            // `Return` (`0x1005C420`).
            MomentaryThink::Return => {
                let value = self.fraction(eng, id);
                self.update_all(g, eng, id, value, false);
                if value > 0.0 {
                    Self::update_target(g, eng, id, value);
                }
            }
        }
    }
}

/// `button_target` (`CButtonTarget`, vtable `0x100DB0E8`): a brush that is shot or used on and
/// off; its `frame` is its state.
#[derive(Default, Clone)]
pub(crate) struct ButtonTarget {
    use_enabled: bool,
}

impl GameEntity for ButtonTarget {
    fn classname(&self) -> &'static str {
        "button_target"
    }

    /// `CButtonTarget::ObjectCaps` (`0x1005BDD0`).
    fn object_caps(&self) -> i32 {
        if self.use_enabled {
            FCAP_IMPULSE_USE
        } else {
            0
        }
    }

    fn takes_damage(&self) -> bool {
        true
    }

    /// `CButtonTarget::Spawn` (`0x1005C9E0`).
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let Some(solid) = button_solid(eng, id, false) else {
            return false;
        };
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.solid = solid;
        v.movetype = MOVETYPE_PUSH;
        self.use_enabled = v.spawnflags & SF_BTARGET_USE != 0;
        if v.spawnflags & SF_BTARGET_ON != 0 {
            v.frame = 1.0;
        }
        eng.link_entity(id, false);
        true
    }

    /// `CButtonTarget::Use` (`0x1005D500`): the targets are told the new state.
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
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        let on = v.frame as i32 != 0;
        if !use_type.should_toggle(on) {
            return;
        }
        v.frame = 1.0 - v.frame;
        let now = if v.frame == 0.0 {
            UseType::Off
        } else {
            UseType::On
        };
        use_targets(g, eng, id, activator, now, 0.0);
    }

    /// `CButtonTarget::TakeDamage` (`0x1005D050`).
    fn take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _inflictor: Option<EdictId>,
        attacker: Option<EdictId>,
        _damage: f32,
        _bits: u32,
    ) -> bool {
        self.use_(g, eng, id, attacker, Some(id), UseType::Toggle, 0.0);
        true
    }
}
