//! Looks on from inside the game, through the hooks plugins have, and counts. It changes nothing
//! and draws no random numbers, so a watched game is the game that would have been played.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cs_engine::collision::Hull;
use cs_engine::consts::SOLID_NOT;
use cs_engine::{EdictId, EngineApi, FMOVE_IGNORE_GLASS, MoveFilter};
use cs_game::mod_hooks::CsHookSink;
use cs_game::player::{MAX_PLAYERS, Team, dmg};
use cs_game::{GameEntity, GameState};
use cs_mod_api::{
    BombEventCtx, HookAction, HookPhase, HostageEventCtx, PlayerKilledCtx, PlayerPostThinkCtx,
    PlayerTakeDamageCtx, RoundEndCtx, RoundStartCtx,
};
use cs_pm::pm::consts::{IN_BACK, IN_FORWARD, IN_MOVELEFT, IN_MOVERIGHT};
use cs_pm::pm::math::angle_vectors;
use glam::Vec3;

use crate::stats::{End, Round, SideStats};

/// A death counts as traded when its killer dies within this time.
pub const TRADE_SECS: f64 = 5.0;
/// Seconds between two looks at where a bot is.
const LOOK_SECS: f64 = 0.1;
/// Walking for this long without getting further than [`STUCK_WAY`] is stuck,
const STUCK_SECS: f64 = 1.0;
const STUCK_WAY: f32 = 16.0;
/// and so is walking most of this time without getting further than [`DITHER_WAY`].
const DITHER_SECS: f64 = 10.0;
const DITHER_WAY: f32 = 48.0;
/// Bots stand still while they buy, with the keys of the walk they will begin. So nobody is looked
/// at before it goes from its place, or this long after the freeze time.
const BUY_SECS: f64 = 5.0;
/// Bots shoot at what blocks their way from this far at most.
const THING_FAR: f32 = 200.0;
/// Only who gets on for this long is free again.
const LOOSE_SECS: f64 = 1.0;
/// Edge of the cubes that places where bots were stuck are gathered in.
const CELL: f32 = 96.0;
/// A shot this close (degrees) to a hidden enemy is aimed at it.
const AT_ENEMY_DEG: f32 = 3.0;

/// Where bots of one team were stuck.
#[derive(Debug, Clone, PartialEq)]
pub struct Stuck {
    pub team: usize,
    pub pos: Vec3,
    pub times: u32,
    pub secs: f64,
    pub longest: f64,
    /// What stood in the way, by class name, or what the bot did when nothing did, and how often.
    pub by: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// The terrorists and the counter-terrorists.
    pub teams: [SideStats; 2],
    pub rounds: Vec<Round>,
    pub stuck: BTreeMap<(usize, [i32; 3]), Stuck>,
}

#[derive(Debug, Clone, Copy)]
struct Look {
    time: f64,
    pos: Vec3,
    walking: bool,
}

#[derive(Debug, Clone, Default)]
struct Bot {
    health: f32,
    clip: Option<(cs_game::weapons::WeaponId, i32)>,
    /// The last shot at an enemy, or at something in the way that broke or will.
    last_shot: f64,
    /// When an enemy was in a free line last, and when to look again.
    last_sight: f64,
    next_sight: f64,
    /// Where it was at the end of the freeze time of this round, until it goes from there.
    start: Option<Vec3>,
    went: bool,
    last_look: f64,
    looks: VecDeque<Look>,
    /// Since when it is stuck, where, and its team.
    stuck: Option<(f64, Vec3, usize)>,
    /// What it was stuck at.
    by: Option<String>,
    /// Since when it seems to get on again.
    loose: Option<f64>,
    /// Until when its time is counted: no second counts twice.
    freed: f64,
}

struct Kill {
    time: f64,
    killer: u8,
    victim: u8,
    victim_team: usize,
}

#[derive(Default)]
struct State {
    /// Counting starts with the next round start.
    armed: bool,
    live: bool,
    seen: Seen,
    /// End of the freeze time of the round that is played.
    go: Option<f64>,
    kills: Vec<Kill>,
    bots: Vec<Bot>,
}

/// The two ends of the watch: one goes into the game, the other stays with the caller.
#[derive(Clone)]
pub struct Watch(Arc<Mutex<State>>);

impl Default for Watch {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            bots: vec![Bot::default(); MAX_PLAYERS],
            ..State::default()
        })))
    }
}

impl Watch {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets everything and counts from the next round start on.
    pub fn arm(&self) {
        *self.state() = State {
            armed: true,
            bots: vec![Bot::default(); MAX_PLAYERS],
            ..State::default()
        };
    }

    pub fn is_live(&self) -> bool {
        self.state().live
    }

    pub fn rounds_done(&self) -> usize {
        self.state().seen.rounds.len()
    }

    /// Ends the watch and returns what was seen.
    pub fn finish(&self) -> Seen {
        let mut s = self.state();
        s.free_all();
        s.live = false;
        std::mem::take(&mut s.seen)
    }
}

fn side(team: Team) -> Option<usize> {
    match team {
        Team::Terrorist => Some(0),
        Team::Ct => Some(1),
        _ => None,
    }
}

fn side_of(g: &GameState, slot: u8) -> Option<usize> {
    side(g.players.get(usize::from(slot))?.as_ref()?.team)
}

impl State {
    /// Ends the time a bot was stuck, if it was.
    fn free(&mut self, slot: usize, end: f64) {
        let bot = &mut self.bots[slot];
        let by = bot.by.take();
        let Some((since, pos, team)) = bot.stuck.take() else {
            return;
        };
        bot.freed = end;
        let secs = (end - since).max(0.0);
        self.seen.teams[team].stuck_secs += secs;
        let cell = (pos / CELL).floor().as_ivec3().to_array();
        let place = self.seen.stuck.entry((team, cell)).or_insert(Stuck {
            team,
            pos,
            times: 0,
            secs: 0.0,
            longest: 0.0,
            by: BTreeMap::new(),
        });
        place.times += 1;
        place.secs += secs;
        place.longest = place.longest.max(secs);
        if let Some(by) = by {
            *place.by.entry(by).or_default() += 1;
        }
    }

    fn free_all(&mut self) {
        for slot in 0..self.bots.len() {
            self.free(slot, self.bots[slot].last_look);
        }
    }

    /// Whether a bot has begun with the round: it has gone from its place, or had time to.
    fn went(&mut self, slot: usize, pos: Vec3, now: f64) -> bool {
        let Some(go) = self.go else {
            return false;
        };
        let bot = &mut self.bots[slot];
        let start = *bot.start.get_or_insert(pos);
        bot.went |= pos.distance(start) > 8.0 || now - go > BUY_SECS;
        bot.went
    }

    /// When the bot has just been found stuck, gives whether it walks to and fro.
    fn look(&mut self, slot: usize, team: usize, look: Look) -> Option<bool> {
        let last = self.bots[slot].last_look;
        let gone = look.time - last;
        if gone < LOOK_SECS - 0.005 {
            return None;
        }
        // A pause (dead, frozen) starts anew.
        if gone > 5.0 * LOOK_SECS {
            self.free(slot, last);
            self.bots[slot].looks.clear();
        }
        let bot = &mut self.bots[slot];
        bot.last_look = look.time;
        if !bot.looks.is_empty() {
            self.seen.teams[team].alive_secs += gone;
        }
        let bot = &mut self.bots[slot];
        while bot
            .looks
            .front()
            .is_some_and(|l| look.time - l.time > DITHER_SECS + 0.05)
        {
            bot.looks.pop_front();
        }
        bot.looks.push_back(look);
        // Whoever fights stays where it is for good reasons.
        let fights = |secs: f64| look.time - bot.last_shot < secs;
        let stays = |secs: f64, way: f32, share: f64| -> Option<Look> {
            let from = look.time - secs - 0.05;
            let first = *bot.looks.iter().find(|l| l.time >= from)?;
            if look.time - first.time < secs - 0.05 {
                return None;
            }
            let (mut n, mut walking) = (0.0, 0.0);
            for l in bot.looks.iter().filter(|l| l.time >= first.time) {
                if l.pos.distance(first.pos) > way {
                    return None;
                }
                n += 1.0;
                walking += f64::from(u8::from(l.walking));
            }
            (walking >= share * n).then_some(first)
        };
        let short = (!fights(STUCK_SECS))
            .then(|| stays(STUCK_SECS, STUCK_WAY, 0.9))
            .flatten();
        let long = (!fights(DITHER_SECS))
            .then(|| stays(DITHER_SECS, DITHER_WAY, 0.7))
            .flatten();
        if let Some(first) = long.or(short) {
            bot.loose = None;
            if bot.stuck.is_some() {
                return None;
            }
            bot.stuck = Some((first.time.max(bot.freed), first.pos, team));
            return Some(short.is_none());
        }
        let since = *bot.loose.get_or_insert(look.time);
        if look.time - since >= LOOSE_SECS {
            self.free(slot, since);
        }
        None
    }
}

/// What stands in the way of a player with these keys.
fn in_the_way(eng: &EngineApi<'_>, id: EdictId, buttons: i32) -> Option<String> {
    let v = eng.ent(id)?;
    let (forward, right, _) = angle_vectors(Vec3::Y * v.v_angle.y);
    let key = |key, way| if buttons & key != 0 { way } else { Vec3::ZERO };
    let way = key(IN_FORWARD, forward)
        + key(IN_BACK, -forward)
        + key(IN_MOVERIGHT, right)
        + key(IN_MOVELEFT, -right);
    let hull = if v.maxs.z - v.mins.z < 50.0 {
        Hull::Crouched
    } else {
        Hull::Standing
    };
    let to = v.origin + way.normalize_or_zero() * 8.0;
    let hit = eng.trace_hull_ents(v.origin, to, hull, MoveFilter::Normal, Some(id));
    let by = eng.ent(hit.ent?)?;
    Some(by.classname.to_string())
}

/// Whether a line of this length from `eye` goes through a box.
fn goes_through(eye: Vec3, way: Vec3, min: Vec3, max: Vec3) -> bool {
    let (mut near, mut far) = (0.0_f32, 1.0_f32);
    for i in 0..3 {
        if way[i].abs() < 1e-6 {
            if eye[i] < min[i] || eye[i] > max[i] {
                return false;
            }
        } else {
            let (a, b) = ((min[i] - eye[i]) / way[i], (max[i] - eye[i]) / way[i]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    near <= far
}

/// Whether a shot goes at something near that can break, like a pane or a vent, and whether it is
/// the first thing the shot hits.
fn thing(eng: &EngineApi<'_>, shooter: EdictId, eye: Vec3, forward: Vec3) -> Option<bool> {
    let way = forward * THING_FAR;
    let hit = eng.trace_line(eye, eye + way, MoveFilter::Normal, Some(shooter));
    let mut at = None;
    let mut meant = None;
    while let Some(id) = eng.find_by_classname(at, "func_breakable") {
        if let (Some(v), Some(e)) = (eng.ent(id), eng.private::<Box<dyn GameEntity>>(id))
            && v.solid != SOLID_NOT
            && e.takes_damage()
            && goes_through(eye, way, v.absmin, v.absmax)
        {
            meant = Some(meant == Some(true) || hit.ent == Some(id));
        }
        at = Some(id);
    }
    meant
}

/// Whether the shooter could see a body at `origin`, and the angle of the shot to it.
fn sight(
    eng: &EngineApi<'_>,
    shooter: EdictId,
    eye: Vec3,
    forward: Vec3,
    enemy: EdictId,
    smokes: &[cs_bot::tactics::SmokeCloud],
) -> Option<(bool, f32)> {
    let v = eng.ent(enemy)?;
    let across = Vec3::new(-(v.origin.y - eye.y), v.origin.x - eye.x, 0.0).normalize_or_zero();
    let points = [
        v.origin,
        v.origin + v.view_ofs,
        v.origin + Vec3::new(0.0, 0.0, v.mins.z + 6.0),
        v.origin + across * 14.0,
        v.origin - across * 14.0,
    ];
    let mut near = f32::MAX;
    let mut free = false;
    for p in points {
        let dir = (p - eye).normalize_or_zero();
        near = near.min(dir.dot(forward).clamp(-1.0, 1.0).acos().to_degrees());
        // `MOVE_NOMONSTERS` through glass.
        free |= eng
            .trace_line_fmove(eye, p, 1 | FMOVE_IGNORE_GLASS, Some(shooter))
            .trace
            .fraction
            >= 1.0
            && !cs_bot::tactics::segment_blocked_by_smoke(eye, p, smokes);
    }
    Some((free, near))
}

fn smokes(eng: &EngineApi<'_>) -> Vec<cs_bot::tactics::SmokeCloud> {
    let mut out = Vec::new();
    let mut at = None;
    while let Some(id) = eng.find_by_classname(at, "grenade") {
        if let Some(center) = eng
            .private::<Box<dyn GameEntity>>(id)
            .and_then(|e| e.smoke_cloud_center())
        {
            out.push(cs_bot::tactics::SmokeCloud {
                center,
                radius: cs_bot::tactics::SMOKE_SPHERE_RADIUS,
            });
        }
        at = Some(id);
    }
    out
}

impl CsHookSink for Watch {
    fn on_round_start(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut RoundStartCtx,
    ) -> HookAction {
        if phase == HookPhase::Post {
            let mut s = self.state();
            s.free_all();
            if s.armed {
                (s.armed, s.live) = (false, true);
            }
            s.go = None;
            s.kills.clear();
            for bot in &mut s.bots {
                (bot.start, bot.went) = (None, false);
            }
        }
        HookAction::Continue
    }

    fn on_freeze_time_end(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
    ) -> HookAction {
        if phase == HookPhase::Post {
            self.state().go = Some(eng.time());
        }
        HookAction::Continue
    }

    fn on_round_end(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut RoundEndCtx,
    ) -> HookAction {
        const GAME_COMMENCING: u8 = 16;
        let mut s = self.state();
        if phase == HookPhase::Post && s.live && ctx.reason != GAME_COMMENCING {
            let winner = match ctx.winner {
                1 => Some(0),
                2 => Some(1),
                _ => None,
            };
            if let Some(w) = winner {
                s.seen.teams[w].won[w] += 1;
                if let Some(way) = End::from_reason(ctx.reason).way() {
                    s.seen.teams[w].by[way] += 1;
                }
                s.seen.teams[1].vip += u32::from(ctx.reason == 2);
                for (side, team) in s.seen.teams.iter_mut().enumerate() {
                    team.played[side] += 1;
                }
            }
            let now = eng.time();
            let secs = now - s.go.unwrap_or(now);
            s.seen.rounds.push(Round {
                winner,
                end: End::from_reason(ctx.reason),
                secs,
            });
        }
        HookAction::Continue
    }

    fn on_player_take_damage(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerTakeDamageCtx,
    ) -> HookAction {
        let health = eng
            .ent(eng.client_edict(ctx.victim))
            .map_or(0.0, |v| v.health.max(0.0));
        let mut s = self.state();
        let Some(bot) = s.bots.get_mut(usize::from(ctx.victim)) else {
            return HookAction::Continue;
        };
        let lost = bot.health - health;
        bot.health = health;
        if phase == HookPhase::Post
            && s.live
            && ctx.damage_bits & dmg::EXPLOSION != 0
            && let Some(by) = ctx.attacker.and_then(|a| side_of(g, a))
            && side_of(g, ctx.victim) != Some(by)
        {
            s.seen.teams[by].grenade_damage += f64::from(lost.max(0.0));
        }
        HookAction::Continue
    }

    fn on_player_killed(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerKilledCtx,
    ) -> HookAction {
        let mut s = self.state();
        let Some(victim_team) = side_of(g, ctx.victim) else {
            return HookAction::Continue;
        };
        if phase != HookPhase::Post || !s.live {
            return HookAction::Continue;
        }
        let now = eng.time();
        s.free(usize::from(ctx.victim), now);
        s.seen.teams[victim_team].deaths += 1;
        let Some((killer, team)) = ctx
            .killer
            .and_then(|k| Some((k, side_of(g, k)?)))
            .filter(|&(_, team)| team != victim_team)
        else {
            s.seen.teams[victim_team].accidents += u32::from(!ctx.team_kill);
            return HookAction::Continue;
        };
        let side = &mut s.seen.teams[team];
        side.kills += 1;
        side.headshots += u32::from(ctx.headshot);
        let traded = s
            .kills
            .iter()
            .any(|k| k.killer == ctx.victim && k.victim_team == team && now - k.time <= TRADE_SECS);
        s.seen.teams[team].trades += u32::from(traded);
        s.kills.push(Kill {
            time: now,
            killer,
            victim: ctx.victim,
            victim_team,
        });
        HookAction::Continue
    }

    /// The end of every command of a player: its shots and where it is.
    fn on_player_post_think(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        phase: HookPhase,
        ctx: &mut PlayerPostThinkCtx,
    ) -> HookAction {
        if phase != HookPhase::Post {
            return HookAction::Continue;
        }
        let slot = usize::from(ctx.slot);
        let Some((p, team)) = g
            .players
            .get(slot)
            .and_then(Option::as_ref)
            .and_then(|p| Some((p, side(p.team)?)))
        else {
            return HookAction::Continue;
        };
        let id = eng.client_edict(ctx.slot);
        let Some(v) = eng.ent(id).filter(|_| p.alive) else {
            return HookAction::Continue;
        };
        let now = eng.time();
        let mut s = self.state();
        if !s.live {
            return HookAction::Continue;
        }

        let clip = p
            .active_item()
            .map(|w| (w, cs_game::mod_hooks::get_weapon_clip(g, ctx.slot, w as u8)));
        let shots: i32 = match (s.bots[slot].clip, clip) {
            (Some((was, before)), Some((is, after))) if was == is => before - after,
            _ => 0,
        };
        s.bots[slot].clip = clip;
        let shots = shots.max(0).unsigned_abs();
        let eye = v.origin + v.view_ofs;
        let (forward, _, _) = angle_vectors(v.v_angle + v.punchangle);
        // Between the shots, too: an enemy who was in sight until a moment ago is fair game.
        let mut at_hidden = false;
        if shots > 0 || now >= s.bots[slot].next_sight {
            let smokes = smokes(eng);
            let mut seen = false;
            for other in 0..MAX_PLAYERS {
                let Some(o) = g.players[other].as_ref() else {
                    continue;
                };
                // The enemy this very shot killed counts as well.
                let there = o.alive
                    || s.kills
                        .iter()
                        .any(|k| usize::from(k.victim) == other && k.time >= now);
                if side(o.team) != Some(1 - team) || !there {
                    continue;
                }
                let enemy = eng.client_edict(other as u8);
                if let Some((free, angle)) = sight(eng, id, eye, forward, enemy, &smokes) {
                    seen |= free;
                    at_hidden |= !free && angle < AT_ENEMY_DEG;
                }
            }
            let bot = &mut s.bots[slot];
            bot.next_sight = now + LOOK_SECS;
            if seen {
                bot.last_sight = now;
            }
        }
        if shots > 0 {
            let bot = &mut s.bots[slot];
            let unseen = now - bot.last_sight > 1.0;
            let thing = unseen.then(|| thing(eng, id, eye, forward)).flatten();
            if !unseen || thing == Some(true) {
                bot.last_shot = now;
            }
            let side = &mut s.seen.teams[team];
            side.shots += shots;
            if thing.is_some() {
                side.at_things += shots;
            } else if unseen {
                side.unseen += shots;
                side.unseen_at_enemy += if at_hidden { shots } else { 0 };
            }
        }

        if !g.rules.is_freeze_period() && s.went(slot, v.origin, now) {
            let keys = IN_FORWARD | IN_BACK | IN_MOVELEFT | IN_MOVERIGHT;
            let look = Look {
                time: now,
                pos: v.origin,
                walking: v.button & keys != 0,
            };
            if let Some(to_and_fro) = s.look(slot, team, look) {
                let free = if to_and_fro {
                    "goes to and fro"
                } else {
                    "nothing in the way"
                };
                let by = in_the_way(eng, id, v.button).unwrap_or_else(|| free.to_string());
                s.bots[slot].by = Some(by);
            }
        }
        HookAction::Continue
    }

    fn on_bomb_planted(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut BombEventCtx,
    ) -> HookAction {
        self.count(phase, |teams| teams[0].planted += 1)
    }

    fn on_bomb_defused(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut BombEventCtx,
    ) -> HookAction {
        self.count(phase, |teams| teams[1].defused += 1)
    }

    fn on_bomb_exploded(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut BombEventCtx,
    ) -> HookAction {
        self.count(phase, |teams| teams[0].exploded += 1)
    }

    fn on_hostage_rescued(
        &mut self,
        _g: &mut GameState,
        _eng: &mut EngineApi<'_>,
        phase: HookPhase,
        _ctx: &mut HostageEventCtx,
    ) -> HookAction {
        self.count(phase, |teams| teams[1].hostages += 1)
    }
}

impl Watch {
    fn count(&self, phase: HookPhase, f: impl FnOnce(&mut [SideStats; 2])) -> HookAction {
        let mut s = self.state();
        if phase == HookPhase::Post && s.live {
            f(&mut s.seen.teams);
        }
        HookAction::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bot that is looked at ten times a second and walks as `way` says.
    fn watch(secs: f64, walking: impl Fn(f64) -> bool, way: impl Fn(f64) -> Vec3) -> Seen {
        let w = Watch::default();
        {
            let mut s = w.state();
            for i in 0..(secs * 10.0) as u32 {
                let time = 100.0 + f64::from(i) * 0.1;
                let look = Look {
                    time,
                    pos: way(time - 100.0),
                    walking: walking(time - 100.0),
                };
                s.look(3, 1, look);
            }
        }
        w.finish()
    }

    #[test]
    fn who_walks_is_not_stuck_and_who_stands_neither() {
        let walks = watch(20.0, |_| true, |t| Vec3::X * (t as f32 * 200.0));
        assert_eq!(walks.teams[1].stuck_secs, 0.0);
        assert!((walks.teams[1].alive_secs - 19.9).abs() < 0.05);
        let camps = watch(60.0, |_| false, |_| Vec3::ZERO);
        assert_eq!(camps.teams[1].stuck_secs, 0.0);
    }

    #[test]
    fn walking_against_a_wall_is_stuck_from_its_start() {
        // Walks two seconds, then five seconds against a wall, then on.
        let way = |t: f64| Vec3::X * (t.min(2.0) + (t - 7.0).max(0.0)) as f32 * 200.0;
        let s = watch(12.0, |_| true, way);
        assert!((s.teams[1].stuck_secs - 5.0).abs() < 0.25, "{s:?}");
        assert_eq!(s.stuck.len(), 1);
        let place = s.stuck.values().next().unwrap();
        assert_eq!((place.team, place.times), (1, 1));
        assert!(place.pos.distance(Vec3::X * 400.0) < 32.0);
    }

    #[test]
    fn dithering_on_one_spot_is_stuck_too() {
        let way = |t: f64| Vec3::Y * ((t * 3.0).sin() as f32) * 20.0;
        let s = watch(30.0, |_| true, way);
        assert!(s.teams[1].stuck_secs > 25.0, "{s:?}");
    }

    /// At the edge of what counts as one spot the bot is stuck now and then.
    #[test]
    fn no_second_is_counted_twice() {
        for size in [40.0, 48.0, 52.0, 60.0, 80.0] {
            // Around a square.
            let way = |t: f64| {
                let (side, on) = ((t % 4.0) as u32, (t % 1.0) as f32 * size);
                match side {
                    0 => Vec3::new(on, 0.0, 0.0),
                    1 => Vec3::new(size, on, 0.0),
                    2 => Vec3::new(size - on, size, 0.0),
                    _ => Vec3::new(0.0, size - on, 0.0),
                }
            };
            let s = watch(60.0, |_| true, way);
            let t = &s.teams[1];
            assert!(t.stuck_secs <= t.alive_secs, "{size}: {s:?}");
            let places: f64 = s.stuck.values().map(|p| p.secs).sum();
            assert!((places - t.stuck_secs).abs() < 1e-6);
        }
    }

    #[test]
    fn a_line_through_a_box() {
        let (min, max) = (Vec3::new(10.0, -5.0, -5.0), Vec3::new(20.0, 5.0, 5.0));
        let hits = |eye, way| goes_through(eye, way, min, max);
        assert!(hits(Vec3::ZERO, Vec3::X * 30.0));
        assert!(!hits(Vec3::ZERO, Vec3::X * 9.0));
        assert!(!hits(Vec3::ZERO, Vec3::X * -30.0));
        assert!(!hits(Vec3::Y * 6.0, Vec3::X * 30.0));
        assert!(hits(Vec3::Y * 6.0, Vec3::new(30.0, -6.0, 0.0)));
        assert!(hits(Vec3::X * 15.0, Vec3::Z));
    }

    /// The keys a bot holds while it buys are no walk.
    #[test]
    fn who_buys_first_is_not_stuck() {
        let w = Watch::default();
        let mut s = w.state();
        s.go = Some(100.0);
        assert!(!s.went(3, Vec3::ZERO, 100.0));
        assert!(!s.went(3, Vec3::X, 104.0));
        assert!(s.went(3, Vec3::X, 105.5));
        assert!(!s.went(4, Vec3::ZERO, 100.0));
        assert!(s.went(4, Vec3::X * 9.0, 100.5));
        assert!(s.went(4, Vec3::ZERO, 100.6));
    }

    /// Who dies while it is stuck is not stuck until the next round.
    #[test]
    fn a_pause_ends_it() {
        let w = Watch::default();
        let at = |time| Look {
            time,
            pos: Vec3::ZERO,
            walking: true,
        };
        for i in 0..40 {
            w.state().look(3, 1, at(100.0 + f64::from(i) * 0.1));
        }
        w.state().look(3, 1, at(200.0));
        let s = w.finish();
        assert!((s.teams[1].stuck_secs - 3.9).abs() < 0.05, "{s:?}");
    }
}
