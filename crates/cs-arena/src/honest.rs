//! Do bots react to what they can neither see nor hear?
//!
//! The same game is played twice. Its enemies have no brain, make no sound, and are taken to
//! another hidden place in the moment before a bot could see them. The second game differs from
//! the first in one thing that is hidden: where they stand, what they carry, whether one of them
//! is dead. Honest bots cannot know it, so every command of every bot has to be the same to the
//! last bit, for the whole game. A bot that does anything else knew something.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use cs_engine::collision::Hull;
use cs_engine::consts::{SOLID_NOT, SOLID_SLIDEBOX};
use cs_engine::{EdictId, EngineApi, FMOVE_IGNORE_GLASS, MoveFilter};
use cs_game::GameState;
use cs_game::mod_hooks::{self, CsHookSink};
use cs_game::player::{DEAD_DEAD, DEAD_NO, Team};
use cs_mod_api::{HookAction, HookPhase, PlayerPostThinkCtx, RoundEndCtx, RoundStartCtx};
use cs_pm::pm::math::angle_vectors;
use cs_vfs::Vfs;
use glam::Vec3;

use crate::options::Options;
use crate::play::{Maps, Table, check, seed_of};

/// Enemies without a brain.
const GHOSTS: usize = 3;
/// How long one is shown, and the time from one to the next.
const SHOWN_SECS: f64 = 1.0;
const SHOW_EVERY: f64 = 12.0;
/// A brain that looks around ten times in a second has noticed by then that an enemy is gone.
const NOTICED_SECS: f64 = 0.5;
/// How long the games of one row have to go on after something hidden became different, all
/// together, to prove anything: bots do not look at everything in every frame. Slowest are the looks
/// for weapons on the floor, 0.4 to 0.6 seconds apart in the new brain and 0.8 in the old one.
const ENOUGH_SECS: f64 = 3.0;
/// Two places nearer than this may look like one to a bot.
const APART: f32 = 200.0;
/// Nobody is hidden nearer to a bot than this, and who comes this near goes away.
const HIDE_FAR: f32 = 500.0;
const TOO_NEAR: f32 = 200.0;
/// Farther than a fall, a cry or a dropped weapon is heard.
const UNHEARD: f32 = 1250.0;

/// What is different in the second game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vary {
    /// Both games are the same. If they are not, the test is broken and says nothing.
    Nothing,
    Place,
    Gone,
    Later,
    Weapon,
    Health,
    Kit,
    Silent,
    Death,
    Loot,
    /// The radar of terrorists shows it, so CTs are the bots of this one.
    Bomb,
    /// Not hidden: whoever does not notice this one is blind, and the rest proves nothing.
    Sight,
}

impl Vary {
    pub const ALL: [(Self, &'static str); 12] = [
        (Self::Nothing, "check: nothing is different"),
        (Self::Place, "never seen, and stands elsewhere"),
        (Self::Gone, "seen for a second, then elsewhere"),
        (Self::Later, "the same, but half a second after it"),
        (Self::Weapon, "another weapon while hidden"),
        (Self::Health, "another health while hidden"),
        (Self::Kit, "another one has the bomb or the kit"),
        (Self::Silent, "dead, and nobody was told"),
        (Self::Death, "dies at another hidden place"),
        (Self::Loot, "its weapon lies at another hidden place"),
        (Self::Bomb, "its bomb lies at another hidden place"),
        (Self::Sight, "check: in plain sight in one game only"),
    ];

    /// The event that makes the games different: before it, they prove nothing.
    fn begins(self) -> &'static str {
        match self {
            Self::Nothing | Self::Place | Self::Weapon | Self::Health | Self::Kit => {
                "the round began"
            }
            Self::Gone => "an enemy went out of sight",
            Self::Later => "an enemy had been gone for a while",
            Self::Silent => "an enemy died silently",
            Self::Death => "an enemy died",
            Self::Loot => "an enemy dropped its weapon",
            Self::Bomb => "an enemy dropped the bomb",
            Self::Sight => "an enemy was shown",
        }
    }

    /// One is shown now and then, so that the bots have something to remember.
    fn shows(self) -> bool {
        !matches!(self, Self::Place | Self::Death | Self::Loot | Self::Bomb)
    }
}

/// Random numbers of the test itself; those of the game stay as they are.
#[derive(Clone)]
struct Dice(u64);

impl Dice {
    fn next(&mut self, n: usize) -> usize {
        // Splitmix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

/// What a bot did in a frame, to the bit.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Did {
    time: f64,
    slot: u8,
    view: Vec3,
    pos: Vec3,
    speed: Vec3,
    keys: i32,
    weapon: i32,
}

impl Did {
    fn same(&self, o: &Self) -> bool {
        let bits = |d: &Self| {
            let v = [d.view, d.pos, d.speed].map(|v| v.to_array().map(f32::to_bits));
            (d.time.to_bits(), d.slot, v, d.keys, d.weapon)
        };
        bits(self) == bits(o)
    }
}

#[derive(Debug, Clone, Copy)]
struct Ghost {
    slot: u8,
    /// Until when it stands in plain sight.
    shown: Option<f64>,
}

struct State {
    vary: Vary,
    second: bool,
    /// Bots walk a little towards hidden enemies: a cheat, for the test of the test.
    leak: bool,
    bots: Team,
    spots: Arc<Vec<Vec3>>,
    ghosts: Vec<Ghost>,
    /// The first enemy is dead in this game and nobody was told.
    silent: bool,
    /// Since when nobody sees the last one that was shown.
    gone: Option<f64>,
    /// The weapon that one of them dropped.
    loot: Option<EdictId>,
    /// Drawn the same in both games.
    both: Dice,
    /// Drawn for the hidden places of each enemy: other ones in the second game, if these are
    /// what is different.
    own: [Dice; GHOSTS],
    armed: bool,
    live: bool,
    /// Whether the round is played, and when the next thing happens.
    next: Option<f64>,
    eyes: Vec<Option<Vec3>>,
    log: Vec<Did>,
    /// What happened, for the report.
    events: Vec<(f64, &'static str)>,
    /// From here on the games may differ: something could be seen that should not have been.
    over: Option<(usize, String)>,
}

#[derive(Clone)]
struct Judge(Arc<Mutex<State>>);

fn enemy(team: Team) -> Team {
    if team == Team::Ct {
        Team::Terrorist
    } else {
        Team::Ct
    }
}

/// Whether a line is free of the map; people, glass and smoke do not count.
fn free(eng: &EngineApi<'_>, from: Vec3, to: Vec3) -> bool {
    let fmove = 1 | FMOVE_IGNORE_GLASS;
    eng.trace_line_fmove(from, to, fmove, None).trace.fraction >= 1.0
}

/// Whether a bit of a standing player at `at` can be seen from `eye`: all points bots look at, and
/// a little more around them.
fn in_sight(eng: &EngineApi<'_>, eye: Vec3, at: Vec3) -> bool {
    let to = (at - eye).truncate().normalize_or_zero();
    let side = Vec3::new(-to.y, to.x, 0.0);
    let sees = |x: f32, z: f32| free(eng, eye, at + side * x + Vec3::Z * z);
    // The view of a standing player is 17 above its middle. The old brain looks for a point below
    // it, the new one for the head, the chest, both sides of it, and the legs.
    let looked_at = [
        (0.0, 17.0 * 0.72),
        (0.0, 17.0),
        (0.0, 19.0),
        (0.0, 9.0),
        (13.0, 9.0),
        (-13.0, 9.0),
        (0.0, -24.0),
    ];
    looked_at.into_iter().any(|(x, z)| sees(x, z))
        || [0.0, -22.0, 22.0].into_iter().any(|x| {
            [0.0, -38.0, 38.0, -18.0, 18.0]
                .into_iter()
                .any(|z| sees(x, z))
        })
}

/// Whether all of a standing player at `at` that matters can be seen from `eye`.
fn in_full_sight(eng: &EngineApi<'_>, eye: Vec3, at: Vec3) -> bool {
    [17.0 * 0.72, 17.0, 19.0, 9.0, 0.0, -24.0]
        .into_iter()
        .all(|z| free(eng, eye, at + Vec3::Z * z))
}

/// Whether a bit of a thing that lies at `at` can be seen from `eye`. Bots look 6 above it.
fn lies_in_sight(eng: &EngineApi<'_>, eye: Vec3, at: Vec3) -> bool {
    let to = (at - eye).truncate().normalize_or_zero();
    let side = Vec3::new(-to.y, to.x, 0.0);
    [0.0, -16.0, 16.0].into_iter().any(|x| {
        [0.0, 6.0, 12.0, 20.0]
            .into_iter()
            .any(|z| free(eng, eye, at + side * x + Vec3::Z * z))
    })
}

/// From how many of some places of the map a thing can be seen that a standing player at `at`
/// has dropped.
fn seen_from(spots: &[Vec3], eng: &EngineApi<'_>, at: Vec3) -> usize {
    let some = spots.iter().step_by(spots.len().div_ceil(40).max(1));
    some.filter(|s| lies_in_sight(eng, **s + Vec3::Z * 17.0, at - Vec3::Z * 36.0))
        .count()
}

fn eye(g: &GameState, eng: &EngineApi<'_>, slot: usize, team: Team) -> Option<Vec3> {
    let p = g.players.get(slot)?.as_ref()?;
    let v = eng.ent(eng.client_edict(slot as u8))?;
    (p.team == team && p.alive).then_some(v.origin + v.view_ofs)
}

fn eyes(g: &GameState, eng: &EngineApi<'_>, team: Team) -> Vec<Vec3> {
    (0..g.players.len())
        .filter_map(|slot| eye(g, eng, slot, team))
        .collect()
}

fn fits(eng: &EngineApi<'_>, at: Vec3) -> bool {
    let hit = eng.trace_hull_ents(at, at, Hull::Standing, MoveFilter::Normal, None);
    !hit.trace.start_solid && !hit.trace.all_solid
}

/// A place in the map no bot can see, at least `far` from all of them.
fn inside_spot(
    spots: &[Vec3],
    dice: &mut Dice,
    g: &GameState,
    eng: &EngineApi<'_>,
    bots: Team,
    far: f32,
) -> Option<Vec3> {
    let eyes = eyes(g, eng, bots);
    let hidden = |at: Vec3| {
        let from = |eye: &Vec3| eye.distance(at) > far && !in_sight(eng, *eye, at);
        eyes.iter().all(from)
    };
    (0..200)
        .map(|_| spots[dice.next(spots.len())])
        .find(|at| hidden(*at) && fits(eng, *at))
}

/// The same, or behind the outer walls: in a small or an open map there may be none.
fn hidden_spot(
    spots: &[Vec3],
    dice: &mut Dice,
    g: &GameState,
    eng: &EngineApi<'_>,
    bots: Team,
    far: f32,
) -> Option<Vec3> {
    inside_spot(spots, dice, g, eng, bots, far).or_else(|| {
        let eyes = eyes(g, eng, bots);
        let hidden = |at: Vec3| {
            let from = |eye: &Vec3| eye.distance(at) > far && !in_sight(eng, *eye, at);
            eyes.iter().all(from)
        };
        let low = spots.iter().copied().reduce(Vec3::min)?;
        let high = spots.iter().copied().reduce(Vec3::max)?;
        (0..100)
            .map(|_| {
                let out = 300.0 + dice.next(1500) as f32;
                let along = dice.next(1000) as f32 / 1000.0;
                let mut at = low + (high - low) * along;
                match dice.next(4) {
                    0 => at.x = low.x - out,
                    1 => at.x = high.x + out,
                    2 => at.y = low.y - out,
                    _ => at.y = high.y + out,
                }
                at
            })
            .find(|at| at.abs().max_element() < 4000.0 && hidden(*at))
    })
}

/// Stands a player there, as if it had always been there.
fn stand(eng: &mut EngineApi<'_>, slot: u8, at: Vec3, solid: bool) {
    let id = eng.client_edict(slot);
    if let Some(v) = eng.ent_mut(id) {
        v.velocity = Vec3::ZERO;
        v.basevelocity = Vec3::ZERO;
        // Shots through a wall must not find it.
        v.solid = if solid { SOLID_SLIDEBOX } else { SOLID_NOT };
    }
    eng.set_origin(id, at);
}

fn came(slot: u8, eye: Vec3, what: &str, at: Vec3) -> String {
    let far = eye.distance(at);
    format!("bot {slot} at {eye:.0} could see {what} at {at:.0}, {far:.0} away")
}

impl State {
    fn event(&mut self, eng: &EngineApi<'_>, what: &'static str) {
        self.events.push((eng.time(), what));
    }

    fn end(&mut self, why: String) {
        let len = self.log.len();
        self.over.get_or_insert((len, why));
    }

    /// Gives the ghost `i` its things: those of a hidden one, or of one that is seen.
    fn dress(&self, g: &mut GameState, eng: &mut EngineApi<'_>, i: usize, seen: bool) {
        let slot = self.ghosts[i].slot;
        let other = |vary| self.second && self.vary == vary && !seen;
        mod_hooks::strip_user_weapons(g, eng, slot);
        let gun = if other(Vary::Weapon) {
            "weapon_usp"
        } else {
            "weapon_ak47"
        };
        mod_hooks::give_item(g, eng, slot, gun);
        let health = if other(Vary::Health) { 3.0 } else { 100.0 };
        mod_hooks::set_player_health(g, eng, slot, health);
        // Only the first two, who are never shown in this game, have a bomb or a kit.
        if i == usize::from(other(Vary::Kit)) {
            let kit = if self.bots == Team::Ct {
                "weapon_c4"
            } else {
                "item_thighpack"
            };
            mod_hooks::give_item(g, eng, slot, kit);
        }
    }

    fn hide(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, i: usize) {
        self.ghosts[i].shown = None;
        let spots = self.spots.clone();
        let at = [HIDE_FAR, TOO_NEAR + 50.0]
            .into_iter()
            .find_map(|far| hidden_spot(&spots, &mut self.own[i], g, eng, self.bots, far));
        match at {
            Some(at) => stand(eng, self.ghosts[i].slot, at, false),
            None => self.end("no hidden place was left".to_string()),
        }
    }

    /// Stands one of the enemies before the eyes of a bot; gives whether there was a place.
    fn show(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>) -> bool {
        // The first two may carry something another, or be dead.
        let i = GHOSTS - 1;
        let looks: Vec<(Vec3, Vec3)> = (0..g.players.len())
            .filter_map(|slot| {
                let eye = eye(g, eng, slot, self.bots)?;
                let v = eng.ent(eng.client_edict(slot as u8))?;
                Some((eye, angle_vectors(v.v_angle).0))
            })
            .collect();
        if looks.is_empty() {
            return false;
        }
        let (eye, forward) = looks[self.both.next(looks.len())];
        let at = (0..200)
            .map(|_| self.spots[self.both.next(self.spots.len())])
            .find(|at| {
                let to = *at - eye;
                (200.0..1500.0).contains(&to.length())
                    && to.normalize().dot(forward) > 0.7
                    && looks.iter().all(|(eye, _)| eye.distance(*at) > 150.0)
                    && in_full_sight(eng, eye, *at)
                    && fits(eng, *at)
            });
        let Some(at) = at else {
            return false;
        };
        self.event(eng, "an enemy was shown");
        self.dress(g, eng, i, true);
        if self.vary != Vary::Sight || !self.second {
            stand(eng, self.ghosts[i].slot, at, true);
        }
        self.ghosts[i].shown = Some(eng.time() + SHOWN_SECS);
        true
    }

    /// The first enemy dies where nobody sees or hears it; gives whether it could.
    fn die(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>) -> bool {
        let slot = self.ghosts[0].slot;
        match self.vary {
            Vary::Silent => {
                if self.second {
                    self.silent = true;
                    let id = eng.client_edict(slot);
                    if let Some(v) = eng.ent_mut(id) {
                        v.deadflag = DEAD_DEAD;
                    }
                    if let Some(p) = g.players[usize::from(slot)].as_mut() {
                        p.alive = false;
                    }
                }
                self.event(eng, "an enemy died silently");
            }
            Vary::Death | Vary::Loot | Vary::Bomb => {
                // Two such places, for both games to know that there are; each takes one.
                let spots = self.spots.clone();
                let mut dice = self.both.clone();
                self.both.next(2);
                let falls = self.vary != Vary::Death;
                let mut far = |not: Option<Vec3>| {
                    if !falls {
                        return hidden_spot(&spots, &mut dice, g, eng, self.bots, UNHEARD);
                    }
                    // The game ends for us when a bot comes to where it sees the thing on the
                    // floor: take a remote place, and not the same one for both games. Outside
                    // of the map it would fall for ever.
                    let mut one = || {
                        [UNHEARD, HIDE_FAR, TOO_NEAR + 50.0]
                            .into_iter()
                            .find_map(|far| inside_spot(&spots, &mut dice, g, eng, self.bots, far))
                    };
                    let some: Vec<Vec3> = (0..8).filter_map(|_| one()).collect();
                    some.into_iter()
                        .filter(|at| not.is_none_or(|not| at.distance(not) > APART))
                        .min_by_key(|at| seen_from(&spots, eng, *at))
                };
                let Some(p) = far(None) else {
                    return false;
                };
                let Some(q) = far(Some(p)) else {
                    return false;
                };
                let at = if self.second { q } else { p };
                let before = eng.ent(eng.client_edict(slot)).map(|v| v.origin);
                stand(eng, slot, at, false);
                if self.vary == Vary::Death {
                    mod_hooks::strip_user_weapons(g, eng, slot);
                    mod_hooks::set_player_godmode(eng, slot, false);
                    mod_hooks::slay_player(g, eng, slot, true);
                    self.event(eng, "an enemy died");
                } else {
                    let bomb = self.vary == Vary::Bomb;
                    let old = boxes(eng);
                    mod_hooks::drop_slot(g, eng, slot, if bomb { 5 } else { 1 });
                    self.loot = boxes(eng).into_iter().find(|id| !old.contains(id));
                    // It falls down where it is and does not fly into sight.
                    if let Some(v) = self.loot.and_then(|id| eng.ent_mut(id)) {
                        v.velocity = Vec3::ZERO;
                    }
                    // Only the weapon is what differs.
                    if let Some(before) = before {
                        stand(eng, slot, before, false);
                    }
                    if self.loot.is_none() {
                        self.end("the enemy had nothing to drop".to_string());
                    }
                    self.event(
                        eng,
                        if bomb {
                            "an enemy dropped the bomb"
                        } else {
                            "an enemy dropped its weapon"
                        },
                    );
                }
            }
            _ => {}
        }
        true
    }

    fn wake(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>) {
        if std::mem::take(&mut self.silent) {
            let slot = self.ghosts[0].slot;
            let id = eng.client_edict(slot);
            if let (Some(v), Some(p)) = (eng.ent_mut(id), g.players[usize::from(slot)].as_mut()) {
                v.deadflag = DEAD_NO;
                p.alive = true;
            }
        }
    }

    /// After the command of a bot: writes down what it did and sees that nothing hidden is seen.
    fn after(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) {
        let id = eng.client_edict(slot);
        let index = usize::from(slot);
        let Some(p) = g.players[index].as_ref() else {
            return;
        };
        if p.team != self.bots {
            return;
        }
        let (alive, weapon) = (p.alive, p.active_item().map_or(0, |w| w as i32));
        let hidden: Vec<(usize, Vec3)> = (self.ghosts.iter().enumerate())
            .filter(|(_, ghost)| ghost.shown.is_none())
            .filter_map(|(i, ghost)| Some((i, eng.ent(eng.client_edict(ghost.slot))?.origin)))
            .collect();
        let loot = self.loot.and_then(|id| Some((id, eng.ent(id)?.origin)));
        if self.leak
            && let Some((_, at)) = hidden.first()
            && let Some(v) = eng.ent_mut(id)
        {
            v.velocity += (*at - v.origin).normalize_or_zero();
        }
        let Some(v) = eng.ent(id) else {
            return;
        };
        // A door may have opened since this bot was looked at, before it thought.
        if alive && let Some(eye) = self.eyes[index] {
            let enemy = hidden.iter().find(|(_, at)| in_sight(eng, eye, *at));
            let thing = loot.filter(|(_, at)| lies_in_sight(eng, eye, *at));
            if let Some((_, at)) = enemy {
                self.end(came(slot, eye, "an enemy", *at));
            } else if let Some((_, at)) = thing {
                self.end(came(slot, eye, "the thing", at));
            }
        }
        self.log.push(Did {
            time: eng.time(),
            slot,
            view: v.v_angle,
            pos: v.origin,
            speed: v.velocity,
            keys: v.button,
            weapon,
        });
        let eye = v.origin + v.view_ofs;
        self.eyes[index] = alive.then_some(eye);
        if !alive {
            return;
        }
        for (i, at) in hidden {
            if eye.distance(at) < TOO_NEAR || in_sight(eng, eye, at) {
                self.hide(g, eng, i);
            }
        }
        // To take the weapon away now would come too late: bots may know for a moment longer where
        // things on the floor were.
        if let Some((_, at)) = loot
            && lies_in_sight(eng, eye, at)
        {
            self.end(came(slot, eye, "the thing", at));
        }
    }

    /// Once in a frame.
    fn frame(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>) {
        let now = eng.time();
        for i in 0..self.ghosts.len() {
            if self.ghosts[i].shown.is_some_and(|until| now >= until) {
                self.dress(g, eng, i, false);
                self.event(eng, "an enemy went out of sight");
                if self.vary == Vary::Gone && self.second {
                    self.own[i].0 ^= 1 << 41;
                }
                if self.vary == Vary::Later {
                    // At first it is at the same place in both games, also the next time.
                    self.own[i] = Dice(self.both.next(usize::MAX) as u64);
                }
                self.hide(g, eng, i);
                self.gone = Some(now);
            }
        }
        if self.vary == Vary::Later && self.gone.is_some_and(|t| now >= t + NOTICED_SECS) {
            self.gone = None;
            self.event(eng, "an enemy had been gone for a while");
            if self.second {
                self.own[GHOSTS - 1].0 ^= 1 << 41;
                self.hide(g, eng, GHOSTS - 1);
            }
        }
        if g.rules.is_freeze_period() {
            return;
        }
        // A while after the start, so that the bots are on their ways.
        let next = *self.next.get_or_insert(now + 4.0);
        if now < next {
            return;
        }
        let dies = matches!(
            self.vary,
            Vary::Silent | Vary::Death | Vary::Loot | Vary::Bomb
        );
        let done = if dies && self.next_is_death() {
            self.die(g, eng)
        } else {
            !self.vary.shows() || self.show(g, eng)
        };
        // Not in every frame: to look for a place takes a while.
        self.next = Some(now + if done { SHOW_EVERY } else { 0.5 });
    }

    /// One dies once in a round, before anything is shown.
    fn next_is_death(&self) -> bool {
        let since = |what: &str| self.events.iter().rposition(|(_, e)| e.contains(what));
        since("died").max(since("dropped")) < since("round")
    }
}

fn boxes(eng: &EngineApi<'_>) -> Vec<EdictId> {
    let mut out = Vec::new();
    while let Some(id) = eng.find_by_classname(out.last().copied(), "weaponbox") {
        out.push(id);
    }
    out
}

impl Judge {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl CsHookSink for Judge {
    fn on_round_start(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut RoundStartCtx,
    ) -> HookAction {
        if phase == HookPhase::Post {
            let mut s = self.state();
            if s.armed {
                s.live = true;
                s.next = None;
                s.gone = None;
                s.loot = None;
                s.eyes.fill(None);
                s.event(eng, "the round began");
                for i in 0..s.ghosts.len() {
                    mod_hooks::set_player_godmode(eng, s.ghosts[i].slot, true);
                    s.dress(g, eng, i, false);
                }
                for i in 0..s.ghosts.len() {
                    s.hide(g, eng, i);
                }
            }
        }
        HookAction::Continue
    }

    fn on_round_end(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut RoundEndCtx,
    ) -> HookAction {
        if phase == HookPhase::Pre {
            self.state().wake(g, eng);
        }
        HookAction::Continue
    }

    fn on_player_post_think(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerPostThinkCtx,
    ) -> HookAction {
        let mut s = self.state();
        if phase != HookPhase::Post {
            return HookAction::Continue;
        }
        if s.ghosts.is_empty() {
            for name in ["Ghost 1", "Ghost 2", "Ghost 3"] {
                let team = enemy(s.bots);
                if let Some(slot) = cs_game::teams::add_idle_player(g, eng, name, team) {
                    s.ghosts.push(Ghost { slot, shown: None });
                }
            }
        }
        if s.live && s.ghosts.len() == GHOSTS {
            let first = (s.log.last()).is_none_or(|did| did.time.to_bits() != eng.time().to_bits());
            if first {
                s.frame(g, eng);
            }
            s.after(g, eng, ctx.slot);
        }
        HookAction::Continue
    }
}

/// Two games compared.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub vary: Vary,
    pub seed: u32,
    /// Seconds that were compared, and in which everything was the same.
    pub secs: f64,
    /// How often in this time something hidden became different.
    pub times: usize,
    /// Seconds of it after that had happened for the first time.
    pub after: f64,
    /// What was different first.
    pub apart: Option<String>,
    /// When and why the comparison ended early: something hidden came into sight after all.
    pub seen: Option<(f64, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Honest {
    pub map: String,
    pub pairs: Vec<Pair>,
    pub errors: Vec<String>,
}

fn game(
    map: &crate::play::Map,
    vfs: &Vfs,
    o: &Options,
    (vary, k, second): (Vary, u32, bool),
) -> Result<State, String> {
    let seed = seed_of(o, &map.name, k);
    let bots = if k.is_multiple_of(2) || vary == Vary::Bomb {
        Team::Ct
    } else {
        Team::Terrorist
    };
    let salt = u64::from(second && vary == Vary::Place) << 41;
    let own = |n: u64| Dice(u64::from(seed) | (n << 32) | salt);
    let judge = Judge(Arc::new(Mutex::new(State {
        vary,
        second,
        leak: o.cheat,
        bots,
        spots: map.spots.clone(),
        ghosts: Vec::new(),
        silent: false,
        gone: None,
        loot: None,
        both: Dice(u64::from(seed)),
        own: [own(1), own(2), own(3)],
        armed: false,
        live: false,
        next: None,
        eyes: vec![None; cs_game::player::MAX_PLAYERS],
        log: Vec::new(),
        events: Vec::new(),
        over: None,
    })));
    let mut cvars = vec![
        // Nobody ends the round but the bomb and the time.
        ("mp_roundtime".to_string(), "2".to_string()),
        ("mp_freezetime".to_string(), "2".to_string()),
    ];
    cvars.extend(o.set.iter().cloned());
    let slots = o.players + GHOSTS as u8;
    let mut t = Table::new(map, vfs, &cvars, slots, seed, Some(Box::new(judge.clone())))?;
    t.step(10);
    for _ in 0..o.players {
        t.server.console_command(match bots {
            Team::Ct => "bot_add_ct",
            _ => "bot_add_t",
        });
        t.step(3);
    }
    t.step(300);
    let joined = t.server.fake_client_count();
    if joined != usize::from(slots) || judge.state().ghosts.len() != GHOSTS {
        return Err(format!("only {joined} of {slots} players could join"));
    }
    judge.state().armed = true;
    t.server.console_command("sv_restart 1");
    t.step(110 + o.secs * 100);
    drop(t);
    if !judge.state().live {
        return Err("the game does not start".to_string());
    }
    let state = Arc::try_unwrap(judge.0).map_err(|_| "the game goes on".to_string())?;
    Ok(state.into_inner().unwrap_or_else(PoisonError::into_inner))
}

/// Says when and how the second game went another way.
fn differs(a: &Did, b: &Did, before: &[(f64, &'static str)]) -> String {
    let first = before.first().map_or(0.0, |e| e.0);
    let what = if a.slot != b.slot || a.time.to_bits() != b.time.to_bits() {
        "another bot had its turn".to_string()
    } else if a.view.to_array().map(f32::to_bits) != b.view.to_array().map(f32::to_bits) {
        format!(
            "looked to {:.2} {:.2}, not {:.2} {:.2}",
            a.view.x, a.view.y, b.view.x, b.view.y
        )
    } else if a.keys != b.keys {
        format!("pressed {:#x}, not {:#x}", a.keys, b.keys)
    } else if a.weapon != b.weapon {
        format!("held weapon {}, not {}", a.weapon, b.weapon)
    } else {
        format!("went at {:.1}, not {:.1}", a.speed, b.speed)
    };
    let last = (before.iter().rev())
        .find(|e| e.0 <= a.time)
        .map_or(String::new(), |(t, what)| {
            format!(", {:.2} s after {what}", a.time - t)
        });
    format!(
        "{:.2} s: bot {} at {:.0} {:.0} {:.0} {what}{last}",
        a.time - first,
        a.slot,
        a.pos.x,
        a.pos.y,
        a.pos.z
    )
}

fn compare(vary: Vary, seed: u32, a: &State, b: &State) -> Result<Pair, String> {
    if a.log.is_empty() || a.events.is_empty() {
        return Err("no bot did anything".to_string());
    }
    let end = |s: &State| s.over.as_ref().map_or(s.log.len(), |o| o.0);
    let until = end(a).min(end(b));
    let same = (a.log.iter().zip(&b.log))
        .take(until)
        .position(|(a, b)| !a.same(b));
    let last = same.unwrap_or(until).min(a.log.len() - 1);
    let first = [a, b].into_iter().find(|s| end(s) == until);
    let why = first.and_then(|s| Some(s.over.as_ref()?.1.clone()));
    let changes = (a.events.iter())
        .filter(|e| e.1 == vary.begins() && e.0 < a.log[last].time)
        .map(|e| e.0);
    Ok(Pair {
        vary,
        seed,
        secs: a.log[last].time - a.log[0].time,
        times: changes.clone().count(),
        after: (changes.clone().next()).map_or(0.0, |t| a.log[last].time - t),
        apart: same.map(|n| differs(&a.log[n], &b.log[n], &a.events)),
        seen: (why.filter(|_| same.is_none())).map(|why| (a.log[last].time - a.events[0].0, why)),
    })
}

/// `--honest` of the command line; gives the exit code.
pub fn main(o: &Options) -> u8 {
    let Ok(vfs) = Vfs::discover(o.gamedir.as_deref(), Default::default()) else {
        println!("No game files found: nothing to play on. Give --gamedir or set CS16_GAMEDIR.");
        return 0;
    };
    let set: Vec<String> = o.set.iter().map(|(n, v)| format!("{n}={v}")).collect();
    println!(
        "Do bots know what is hidden? {} bots against {GHOSTS} enemies without a brain, {} pairs \
         of games of {} s for each hidden thing, seed {}, {}\n",
        o.players,
        o.games,
        o.secs,
        o.seed,
        if set.is_empty() {
            "the defaults".to_string()
        } else {
            set.join(",")
        }
    );
    match run_on(&vfs, o, |map| println!("{}", map.text())) {
        Ok(maps) => {
            let bad = maps.iter().filter(|m| !m.passed()).count();
            println!("{} of {} maps are clean.", maps.len() - bad, maps.len());
            u8::from(bad > 0)
        }
        Err(e) => {
            eprintln!("error: {e}");
            2
        }
    }
}

/// Plays all maps; `done` gets each in the order asked for.
pub fn run_on(
    vfs: &Vfs,
    o: &Options,
    mut done: impl FnMut(&Honest),
) -> Result<Vec<Honest>, String> {
    check(o)?;
    let maps = Maps::new(vfs, &o.maps);
    let mut all: VecDeque<(usize, usize, u32)> = VecDeque::new();
    for k in 0..o.games {
        for v in 0..o.kinds.len() {
            all.extend((0..o.maps.len()).map(|m| (m, v, k)));
        }
    }
    let each = o.kinds.len() * o.games as usize;
    let jobs = Mutex::new(all);
    let work = |tx: mpsc::Sender<(usize, usize, Result<Pair, String>)>| {
        loop {
            let next = jobs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            let Some((m, v, k)) = next else {
                return;
            };
            let vary = o.kinds[v];
            let pair = crate::play::guarded(|| {
                let map = maps.get(m)?;
                let play = |second| game(map, vfs, o, (vary, k, second));
                compare(vary, k, &play(false)?, &play(true)?)
            });
            let at = k as usize * o.kinds.len() + v;
            if tx.send((m, at, pair)).is_err() {
                return;
            }
        }
    };
    let mut reports: Vec<Honest> = Vec::new();
    std::thread::scope(|scope| -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        for _ in 0..o.jobs.clamp(1, each * o.maps.len().max(1)) {
            let tx = tx.clone();
            crate::play::big_thread()
                .spawn_scoped(scope, || work(tx))
                .map_err(|e| format!("no thread: {e}"))?;
        }
        drop(tx);
        type Slots = Vec<Option<Result<Pair, String>>>;
        let mut slots: Vec<Slots> = vec![vec![None; each]; o.maps.len()];
        for (m, at, pair) in rx {
            slots[m][at] = Some(pair);
            while let Some(row) = slots
                .get(reports.len())
                .filter(|row| row.iter().all(Option::is_some))
            {
                let mut report = Honest {
                    map: o.maps[reports.len()].clone(),
                    pairs: Vec::new(),
                    errors: Vec::new(),
                };
                for pair in row.iter().flatten() {
                    match pair {
                        Ok(pair) => report.pairs.push(pair.clone()),
                        Err(e) if !report.errors.contains(e) => report.errors.push(e.clone()),
                        Err(_) => {}
                    }
                }
                done(&report);
                reports.push(report);
            }
        }
        Ok(())
    })?;
    Ok(reports)
}

impl Honest {
    fn of(&self, vary: Vary) -> impl Iterator<Item = &Pair> {
        self.pairs.iter().filter(move |p| p.vary == vary)
    }

    /// Pairs in which a bot knew what it could not know. A death that nobody is told of is only
    /// shown: a normal game always tells.
    pub fn cheats(&self) -> usize {
        let fair = [Vary::Nothing, Vary::Silent, Vary::Sight];
        let apart = |p: &&Pair| !fair.contains(&p.vary) && p.apart.is_some();
        self.pairs.iter().filter(apart).count()
    }

    /// Whether the same game comes out the same.
    pub fn repeats(&self) -> bool {
        self.of(Vary::Nothing).all(|p| p.apart.is_none())
    }

    /// Whether the bots notice what they may.
    pub fn sees(&self) -> bool {
        self.of(Vary::Sight).any(|p| p.apart.is_some())
    }

    /// Seconds that were compared after a hidden thing had become different, in all games.
    fn after(&self, vary: Vary) -> f64 {
        self.of(vary).map(|p| p.after).fold(0.0, |a, b| a + b)
    }

    /// Whether every hidden thing that was played was different for long enough.
    fn tried(&self) -> bool {
        let told = |p: &Pair| {
            self.of(p.vary).any(|p| p.apart.is_some()) || self.after(p.vary) >= ENOUGH_SECS
        };
        self.pairs.iter().all(told)
    }

    pub fn passed(&self) -> bool {
        self.errors.is_empty()
            && self.repeats()
            && self.cheats() == 0
            && self.sees()
            && self.tried()
    }

    pub fn text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = format!("{}\n", self.map);
        for (vary, name) in Vary::ALL {
            let n = self.of(vary).count();
            if n == 0 {
                continue;
            }
            let apart: Vec<(u32, &String)> = self
                .of(vary)
                .filter_map(|p| Some((p.seed, p.apart.as_ref()?)))
                .collect();
            let secs = self.of(vary).map(|p| p.secs).fold(0.0, |a, b| a + b);
            let times: usize = self.of(vary).map(|p| p.times).sum();
            let says = match (vary, apart.len()) {
                (Vary::Sight, 0) => "NOBODY NOTICED: this proves nothing".to_string(),
                (Vary::Sight, k) => format!("noticed in {k} of {n} games"),
                (Vary::Nothing, k @ 1..) => {
                    format!("NOT THE SAME in {k} of {n} games: the rest proves nothing")
                }
                (Vary::Silent, k @ 1..) => {
                    format!("they count the living themselves in {k} of {n} games (a note only)")
                }
                (_, 0) if self.after(vary) < ENOUGH_SECS => {
                    format!("ONLY {:.1} S AFTER IT: proves nothing", self.after(vary))
                }
                (_, 0) => format!(
                    "the same in all {n} games: {secs:.0} s, {times} times, {:.0} s after it",
                    self.after(vary)
                ),
                (_, k) => format!("BOTS KNEW in {k} of {n} games"),
            };
            let _ = writeln!(out, "  {name:<42} {says}");
            if vary != Vary::Sight {
                for (seed, apart) in apart.iter().take(4) {
                    let _ = writeln!(out, "      game {}: {apart}", seed + 1);
                }
                for (p, (secs, why)) in self.of(vary).filter_map(|p| Some((p, p.seen.as_ref()?))) {
                    let game = p.seed + 1;
                    let _ = writeln!(out, "      game {game}: compared up to {secs:.2} s: {why}");
                }
            }
        }
        for e in &self.errors {
            let _ = writeln!(out, "  BROKEN {e}");
        }
        out
    }
}
