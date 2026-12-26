//! The body of the new brain ([`cs_bot::smart`]): what the game shows a bot, and what the bot does.
//!
//! The brain gets what a player at a screen gets. Enemies are handed over as they are, since only
//! the brain's own eyes look at them; where they are never leaves [`cs_bot::smart::sight`] unseen.

use std::sync::Arc;

use cs_bot::smart::map::{Cell, Maker, MapSense};
use cs_bot::smart::money::{self, Purse};
use cs_bot::smart::team::Desk;
use cs_bot::smart::{
    Act, Around, BLIND, Block, Dice, Hostage, Id, Lying, Mate, Me, Mind, Noise, Order, Other,
    Planted, Round, Skill, Smart, Team as Crew,
};
use cs_bot::tactics::OutgoingRadio;
use glam::Vec2;

use super::*;
use crate::rules::WinStatus;

mod shop;

/// Seconds between two looks at the entities of the map.
const SCAN: f32 = 0.1;
/// Lines for the picture of the map that are drawn in a frame while it is made.
const LINES: usize = 1200;
/// Searches for a grenade throw in a frame, for all bots together.
const THROWS: u8 = 1;
/// Seconds for which a sound can still be heard by a bot that thinks later.
const SOUND_AGE: f32 = 0.5;
/// With the walk key a player has this part of the speed.
const WALK: f32 = 0.52;

/// What the settings say for one team.
#[derive(Debug, Clone, Copy, Default)]
struct Side {
    on: bool,
    skill: Skill,
    /// `bot_difficulty`, for the profiles of the classic brain.
    level: Option<BotDifficulty>,
}

/// A living player as the brains get them.
#[derive(Debug, Clone, Copy)]
struct Seen {
    side: usize,
    /// Plugins can make somebody invisible for bots.
    hidden: bool,
    /// Blinded by a flashbang.
    blind: bool,
    mate: Mate,
    other: Other,
}

/// The part of the new brain that all bots share.
#[derive(Debug, Clone, Default)]
pub(crate) struct Smarts {
    sides: [Side; 2],
    settings_of: Option<u64>,
    /// The mesh the picture belongs to: map, and what makes one mesh differ from another.
    of: (String, u64),
    maker: Option<Maker>,
    /// The owner of the server was told that there is no way to go on this map.
    told: bool,
    map: Option<Arc<MapSense>>,
    crews: Vec<Crew>,
    clock: f32,
    round: u32,
    ended: bool,
    next_scan: f32,
    rounds: [Round; 2],
    /// Whether some CT has seen or heard the planted bomb.
    bomb_found: bool,
    /// Who defuses it, as far as terrorists have seen or heard it.
    defuser_found: Option<Id>,
    obstacles: PathObstacles,
    lying: Vec<Lying>,
    /// Who got a weapon from a mate this round.
    gifts: Vec<Id>,
    smokes: Vec<SmokeCloud>,
    noises: Vec<Noise>,
    /// When each player last made a step that can be heard.
    steps: Vec<f32>,
    players: Vec<Seen>,
    heard: u64,
}

/// What belongs to one bot.
#[derive(Debug, Clone)]
pub(super) struct Body {
    mind: Mind,
    /// When to go shopping this round, until it is done.
    shop: Option<f32>,
    /// When to give a weapon to a mate, and then to buy a new one.
    gift: Option<f32>,
    again: Option<f32>,
    round: u32,
    go: Vec2,
}

impl Body {
    /// Turns the view at once, as plugins do.
    pub(super) fn look_along(&mut self, yaw: f32, pitch: f32) {
        self.mind.hand.set(yaw, pitch);
    }
}

fn side_of(team: Team) -> Option<usize> {
    to_bot_team(team).map(|t| usize::from(t == BotTeam::CounterTerrorist))
}

fn bot_team(side: usize) -> BotTeam {
    [BotTeam::Terrorist, BotTeam::CounterTerrorist][side]
}

/// The level of a team that has one of its own.
pub(super) fn level_of(eng: &EngineApi<'_>, team: Team) -> Option<BotDifficulty> {
    let side = side_of(team)?;
    let own = eng.cvar_f32(["bot_difficulty_t", "bot_difficulty_ct"][side]);
    if own < 0.0 {
        return None;
    }
    BotDifficulty::parse(&(own.min(4.0) as i32).to_string())
}

/// Takes over changed settings, for the bots that already play as well.
pub(super) fn read_settings(g: &mut GameState, eng: &EngineApi<'_>) {
    let version = eng.cvars_version();
    if g.bots.smarts.settings_of == Some(version) {
        return;
    }
    g.bots.smarts.settings_of = Some(version);
    let old = g.bots.smarts.sides;
    g.bots.smarts.read_settings(eng);
    for (side, team) in [(0, Team::Terrorist), (1, Team::Ct)] {
        let level = level_of(eng, team).unwrap_or(g.bots.settings.bot_difficulty);
        g.bots.smarts.sides[side].level = Some(level);
        if old[side].level.is_none_or(|l| l == level) {
            continue;
        }
        for slot in 0..MAX_PLAYERS {
            if g.players[slot].as_ref().is_some_and(|p| p.team == team)
                && let Some(b) = g.bots.slots[slot].as_mut()
            {
                let seed = b.id ^ u64::from(g.rng);
                let like = g
                    .bots
                    .profile_db
                    .select_profile_for_team(level, None, &[], seed);
                b.profile.play_like(&like);
            }
        }
    }
}

/// A number that is another one for another mesh: how many areas, and where some of them are.
fn mark(mesh: &NavMesh) -> u64 {
    let all = mesh.areas();
    let some = all.iter().step_by(all.len() / 16 + 1).map(|a| a.center());
    let bits = some.flat_map(|c| c.to_array().map(|x| u64::from(x.to_bits())));
    bits.fold(all.len() as u64, |n, x| {
        (n ^ x).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(23)
    })
}

impl Smarts {
    /// Whether the bots of `team` have the new brain, and it can start.
    pub(super) fn plays(&self, team: Team) -> bool {
        self.map.is_some() && side_of(team).is_some_and(|s| self.sides[s].on)
    }

    fn read_settings(&mut self, eng: &EngineApi<'_>) {
        // The setting of the team, or the one for both.
        let read = |name: &str, side: usize| -> f32 {
            let own = eng.cvar_f32(&format!("{name}_{}", ["t", "ct"][side]));
            if own >= 0.0 { own } else { eng.cvar_f32(name) }
        };
        for (i, side) in self.sides.iter_mut().enumerate() {
            side.on = read("bot_brain", i) >= 1.0;
            let mut skill = Skill::level(read("bot_difficulty", i) as i32);
            for (name, value) in [
                ("bot_skill_aim", &mut skill.aim),
                ("bot_skill_reaction", &mut skill.reaction),
                ("bot_skill_senses", &mut skill.senses),
                ("bot_skill_teamwork", &mut skill.teamwork),
                ("bot_skill_grenades", &mut skill.grenades),
                ("bot_skill_tactics", &mut skill.tactics),
                ("bot_aggression", &mut skill.aggression),
            ] {
                let wanted = read(name, i);
                if wanted >= 0.0 {
                    *value = (wanted / 100.0).min(1.0);
                }
            }
            side.skill = skill;
        }
    }

    /// Makes the picture of the map, a piece in each frame. Whether it was finished just now.
    fn see_map(&mut self, mesh: &NavMesh, name: &str, eng: &EngineApi<'_>, seed: u64) -> bool {
        let mark = mark(mesh);
        if self.of.0 != name || self.of.1 != mark {
            self.of = (name.to_string(), mark);
            (self.map, self.maker, self.told) = (None, None, false);
        }
        if self.map.is_some() {
            return false;
        }
        let maker = self.maker.get_or_insert_with(|| Maker::new(mesh));
        if let Some(map) = maker.work(&EngineNavWorld(eng), LINES) {
            self.maker = None;
            self.crews = (0..2)
                .map(|s| Crew::new(bot_team(s), &map, seed + s as u64))
                .collect();
            self.map = Some(Arc::new(map));
            (self.next_scan, self.players) = (0.0, Vec::new());
        }
        self.map.is_some()
    }

    fn see_players(&mut self, g: &GameState, eng: &EngineApi<'_>, now: f32) {
        self.players.clear();
        self.steps.resize(MAX_PLAYERS, 0.0);
        let steps = eng.cvar_f32("mp_footsteps") != 0.0;
        for (slot, p) in g
            .players
            .iter()
            .enumerate()
            .take(usize::from(eng.max_clients()))
        {
            let Some(p) = p
                .as_ref()
                .filter(|p| p.alive && p.joining == JoinState::Joined)
            else {
                continue;
            };
            let id = slot as Id;
            let (Some(side), Some(v)) = (side_of(p.team), eng.ent(eng.client_edict(id))) else {
                continue;
            };
            if v.deadflag != DEAD_NO {
                continue;
            }
            let weapon = p.active_item.and_then(to_bot_weapon);
            let primary = p.items[PRIMARY_WEAPON_SLOT].first();
            let ducked = v.flags & FL_DUCKING != 0;
            // Who runs is heard; who walks or crouches is not.
            let runs = v.flags & FL_ONGROUND != 0 && !ducked;
            if runs
                && steps
                && !p.silent_footsteps
                && v.velocity.truncate().length() > 155.0
                && (now - self.steps[slot]).abs() > 0.3
            {
                self.steps[slot] = now;
                self.noises.push(Noise {
                    from: Some(id),
                    team: Some(bot_team(side)),
                    pos: v.origin,
                    kind: SoundKind::Footstep,
                    reach: SoundKind::Footstep.default_radius(),
                    time: now,
                });
            }
            self.players.push(Seen {
                side,
                hidden: v.flags & cs_engine::consts::FL_NOTARGET != 0,
                blind: compute_flash_alpha(p, now) > BLIND,
                mate: Mate {
                    id,
                    pos: v.origin,
                    vel: v.velocity,
                    yaw: v.v_angle.y,
                    human: !eng.is_fake_client(id),
                    bomb: p.has_c4,
                    kit: p.has_defuser,
                    vip: p.is_vip,
                    health: p.health,
                    weapon,
                    primary: primary.and_then(|i| to_bot_weapon(i.weapon.id)),
                    money: p.money,
                },
                other: Other {
                    id,
                    pos: v.origin,
                    eye: v.origin + v.view_ofs,
                    vel: v.velocity,
                    yaw: v.v_angle.y,
                    ducked,
                    weapon,
                    bomb: p.has_c4,
                    vip: p.is_vip,
                },
            });
        }
    }

    /// Whether a living player of a team looks at a place and sees it.
    fn sees(&self, eng: &EngineApi<'_>, side: usize, at: Vec3) -> bool {
        let mut looking = self.players.iter().filter(|p| p.side == side && !p.blind);
        looking.any(|p| {
            let (yaw, _) = Smart::angles(p.other.eye, at);
            let ahead = angle_diff(yaw, p.mate.yaw).abs() < 45.0;
            ahead && cs_bot::smart::sight::free(&EngineNavWorld(eng), p.other.eye, at, &self.smokes)
        })
    }

    /// Whether a living player of a team is near enough to a sound of this kind.
    fn hears(&self, side: usize, kind: SoundKind) -> bool {
        let ears = self.sides[side].skill.ears();
        self.noises.iter().filter(|n| n.kind == kind).any(|n| {
            let ears = n.reach * ears;
            self.players
                .iter()
                .any(|p| p.side == side && p.mate.pos.distance(n.pos) < ears)
        })
    }

    /// Only the CTs have the hostages on their radar. Terrorists know where they were, until they
    /// see them somewhere else, see that they are gone, or hear one who is told to come along.
    fn terrorists_know(&self, round: &Round, eng: &EngineApi<'_>) -> Vec<Hostage> {
        let old = &self.rounds[0];
        let before = &self.rounds[1].hostages;
        let know = |h: &Hostage| {
            let old = old
                .hostages
                .iter()
                .find(|o| o.id == h.id && old.number == round.number)?;
            let was = before.iter().find(|b| b.id == h.id)?;
            let hears = |p: &Seen| {
                p.side == 0 && p.mate.pos.distance(h.pos) < SoundKind::Hostage.default_radius()
            };
            let called = was.follows.is_none() && h.follows.is_some();
            if self.sees(eng, 0, h.pos) || (called && self.players.iter().any(hears)) {
                return None;
            }
            let gone = h.pos.distance(old.pos) > 60.0 && self.sees(eng, 0, old.pos);
            Some(Hostage {
                follows: if gone { Some(Id::MAX) } else { old.follows },
                ..*old
            })
        };
        round
            .hostages
            .iter()
            .map(|h| know(h).unwrap_or(*h))
            .collect()
    }

    /// The round, as the screens of both teams show it.
    fn see_round(&mut self, g: &GameState, eng: &EngineApi<'_>, now: f32) {
        let left = g.rules.round_remaining(eng.time()) as f32;
        let age = match g.rules.is_freeze_period() {
            true => -left.max(0.001),
            false => (eng.time() - g.rules.round_start_time()) as f32,
        };
        let (planted, blows) = find_planted_c4(eng, now);
        let planted = planted.map(|pos| {
            let (defuser, done) = planted_c4_defuse(eng, now);
            Planted {
                pos: Some(pos),
                blows: now + blows.unwrap_or(0.0),
                defuser: defuser.map(|d| d as Id),
                done: done.map(|d| now + d),
            }
        });
        let hostages: Vec<Hostage> = find_hostages(g, eng)
            .iter()
            .map(|h| Hostage {
                id: h.id,
                pos: h.pos,
                follows: h.follower_id.map(|f| f as Id),
            })
            .collect();
        let alive = [0, 1].map(|s| {
            self.players
                .iter()
                .filter(|p| p.side == s)
                .map(|p| p.mate.id)
                .collect::<Vec<_>>()
        });
        let round = Round {
            now,
            number: self.round,
            age,
            left,
            planted,
            dropped: None,
            hostages,
            alive,
            gravity: eng.cvar_f32("sv_gravity"),
        };
        // The bomb on the floor is on the radar of the terrorists only.
        let dropped = if round.planted.is_none() {
            find_dropped_c4(eng)
        } else {
            None
        };
        let known = self.terrorists_know(&round, eng);
        let mut theirs = Round {
            dropped,
            hostages: known,
            ..round.clone()
        };
        // That somebody defuses it is seen or heard by those who are near.
        let defuser = theirs.planted.and_then(|b| b.defuser);
        if defuser.is_none() || defuser != self.defuser_found {
            let at = theirs
                .planted
                .and_then(|b| b.pos)
                .filter(|_| defuser.is_some());
            let found = at.is_some_and(|at| {
                self.hears(0, SoundKind::BombDefusing) || self.sees(eng, 0, at + Vec3::Z * 20.0)
            });
            self.defuser_found = defuser.filter(|_| found);
        }
        if let Some(bomb) = theirs
            .planted
            .as_mut()
            .filter(|_| self.defuser_found.is_none())
        {
            bomb.defuser = None;
            bomb.done = None;
        }
        // The screen tells CTs that there is a bomb; where, they have to see or to hear.
        self.bomb_found &= round.planted.is_some();
        if let Some(at) = round.planted.and_then(|b| b.pos)
            && !self.bomb_found
        {
            self.bomb_found =
                self.hears(1, SoundKind::BombBeep) || self.sees(eng, 1, at + Vec3::Z * 6.0);
        }
        let mut ours = round;
        if let Some(bomb) = ours.planted.as_mut().filter(|_| !self.bomb_found) {
            bomb.pos = None;
        }
        self.rounds = [theirs, ours];
    }

    /// The captains of both teams: radio calls of people, deaths, plans.
    fn lead(
        &mut self,
        g: &GameState,
        mesh: &NavMesh,
        died: &[(Vec3, usize)],
    ) -> Vec<(Id, RadioMessage)> {
        let mut answers = Vec::new();
        let Some(map) = self.map.clone() else {
            return answers;
        };
        let calls: Vec<&IncomingRadio> = g
            .bots
            .incoming_radios
            .iter()
            .filter(|r| r.event_seq > self.heard)
            .collect();
        let some_alone = g.bots.settings.weapon_restrictions.allow_rogues;
        let this_round = self.of.1 ^ u64::from(self.round) << 8;
        for (side, crew) in self.crews.iter_mut().enumerate() {
            if !self.sides[side].on {
                continue;
            }
            // The few who do not listen to anybody, chosen anew in each round.
            let skill = self.sides[side].skill;
            let alone = |id: &Id| some_alone && skill.plays_alone(this_round ^ u64::from(*id));
            let loners: Vec<Id> = (0..MAX_PLAYERS as Id).filter(alone).collect();
            for (pos, _) in died.iter().filter(|d| d.1 == side) {
                if let Some(cell) = map.at(mesh, *pos) {
                    crew.died(cell);
                }
            }
            let ours = self.players.iter().filter(|p| p.side == side);
            let mates: Vec<Mate> = ours.map(|p| p.mate).collect();
            let feet = |m: &Mate| map.at(mesh, m.pos - Vec3::Z * 28.0);
            let cells: Vec<Option<Cell>> = mates.iter().map(feet).collect();
            let eyes: Vec<(Cell, f32)> = mates
                .iter()
                .zip(&cells)
                .filter_map(|(m, c)| Some(((*c)?, m.yaw)))
                .collect();
            let desk = Desk {
                map: &map,
                round: &self.rounds[side],
                mates: &mates,
                cells: &cells,
                skill: self.sides[side].skill,
                defer_to_people: g.bots.settings.bot_defer_to_human,
                loners: &loners,
            };
            if desk.round.age < 1.0 {
                // Money in the hands counts together with what is carried over.
                let rich = |m: &Mate| m.money + m.primary.map_or(0, money::worth);
                let all: Vec<i32> = mates.iter().map(rich).collect();
                crew.budget = money::budget(bot_team(side), &all, last_round(g), &desk.skill);
            }
            crew.lead(&desk, &eyes);
            for r in calls
                .iter()
                .filter(|r| r.is_human && r.sender_team == bot_team(side))
            {
                let at = map.at(mesh, r.sender_pos - Vec3::Z * 28.0);
                answers.extend(crew.hear(r.sender_id as Id, at, r.message, &desk));
            }
        }
        self.heard = calls.last().map_or(self.heard, |r| r.event_seq);
        answers
    }
}

/// Nothing to save the money for: this round may be the last one of the match.
fn last_round(g: &GameState) -> bool {
    g.rules
        .may_be_last_round([g.num_terrorist_wins, g.num_ct_wins])
}

/// Once in each frame, before the bots move.
pub(super) fn frame(g: &mut GameState, eng: &mut EngineApi<'_>) {
    let now = eng.time() as f32;
    let mut s = std::mem::take(&mut g.bots.smarts);
    let wanted = s.sides.iter().any(|side| side.on);
    if wanted && let Some(mesh) = g.bots.nav_mesh.as_ref() {
        let seed = u64::from(g.rng) ^ 0x5eed;
        if s.see_map(mesh, &g.bots.nav_map_name, eng, seed) {
            // What they remember are places of the old picture.
            for (slot, bot) in (0u8..).zip(&mut g.bots.slots) {
                if let Some(body) = bot.as_mut().and_then(|b| b.body.as_mut()) {
                    body.mind = Mind::new(slot, seed ^ u64::from(slot));
                    body.go = Vec2::ZERO;
                    if let Some(v) = eng.ent(eng.client_edict(slot)) {
                        body.mind.hand.set(v.v_angle.y, 0.0);
                    }
                }
            }
        }
    }
    if !wanted || s.map.is_none() {
        g.bots.smarts = s;
        return;
    }
    if now < s.clock - 0.5 {
        // The clock was turned back, and what we know was not: begin anew.
        if let Some(map) = &s.map {
            s.crews = (0..2)
                .map(|i| Crew::new(bot_team(i), map, u64::from(g.rng) + i as u64))
                .collect();
        }
        s.next_scan = 0.0;
        s.noises.clear();
        s.steps.clear();
        s.round += 1;
    }
    s.clock = now;
    let before: Vec<(Id, Vec3, usize)> = s
        .players
        .iter()
        .map(|p| (p.mate.id, p.mate.pos, p.side))
        .collect();
    s.noises
        .retain(|n| n.kind == SoundKind::Footstep && now - n.time < SOUND_AGE);
    s.see_players(g, eng, now);
    let heard = g
        .bots
        .sound_events
        .iter()
        .filter(|e| e.kind != SoundKind::Footstep && now - e.time < SOUND_AGE);
    s.noises.extend(heard.map(|e| Noise {
        from: e.source_id.map(|id| id as Id),
        team: e.team,
        pos: e.pos,
        kind: e.kind,
        reach: e.radius,
        time: e.time,
    }));
    let died: Vec<(Vec3, usize)> = before
        .iter()
        .filter(|b| !s.players.iter().any(|p| p.mate.id == b.0))
        .map(|b| (b.1, b.2))
        .collect();
    let mut answers = Vec::new();
    if now >= s.next_scan || !died.is_empty() {
        s.next_scan = now + SCAN;
        s.obstacles = collect_obstacles(eng);
        s.lying = lying_weapons(eng);
        // A weapon that bots may not have is not worth a look: the game would not give it to them.
        let may = &g.bots.settings.weapon_restrictions;
        s.lying.retain(|l| may.allows_weapon(l.weapon));
        s.smokes = track_smoke_clouds(g, eng, now);
        s.see_round(g, eng, now);
        if let Some(mesh) = g.bots.nav_mesh.as_ref() {
            answers = s.lead(g, mesh, &died);
        }
        let won = g.rules.win_status();
        if won != WinStatus::None && !s.ended {
            s.ended = true;
            if let Some(map) = s.map.clone() {
                for (side, crew) in s.crews.iter_mut().enumerate() {
                    crew.ended(&map, won == [WinStatus::Terrorists, WinStatus::Cts][side]);
                }
            }
        }
    } else {
        for r in &mut s.rounds {
            r.age += now - r.now;
            r.left -= now - r.now;
            r.now = now;
        }
    }
    for (slot, bot) in g.bots.slots.iter_mut().enumerate() {
        // The next life begins with a new mind.
        if let Some(b) = bot
            .as_mut()
            .filter(|_| !s.players.iter().any(|p| usize::from(p.mate.id) == slot))
        {
            b.body = None;
        }
    }
    g.bots.smarts = s;
    g.bots.smart_scratch.throws = THROWS;
    for (id, said) in answers {
        say(g, eng, id, said);
    }
}

pub(super) fn on_round_restart(g: &mut GameState) {
    let s = &mut g.bots.smarts;
    s.round = s.round.wrapping_add(1);
    s.ended = false;
    s.gifts.clear();
    // Whoever is taken from the game now did not die.
    s.players.clear();
    s.noises.clear();
    s.next_scan = 0.0;
}

/// What a bot with the new brain is doing, in one word.
pub(super) fn doing(g: &GameState, slot: u8) -> Option<&'static str> {
    let bot = g.bots.slots.get(usize::from(slot))?.as_ref()?;
    let team = g.players[usize::from(slot)].as_ref()?.team;
    let body = bot.body.as_ref().filter(|_| g.bots.smarts.plays(team))?;
    Some(body.mind.doing())
}

pub(super) fn why(g: &GameState, slot: u8) -> Option<String> {
    let bot = g.bots.slots.get(usize::from(slot))?.as_ref()?;
    let p = g.players.get(usize::from(slot))?.as_ref()?;
    let blind = match p.blind_until_time > bot.prev_cmd_time {
        true => "blind, ",
        false => "",
    };
    bot.body
        .as_ref()
        .map(|b| format!("{blind}{}", b.mind.why()))
}

fn say(g: &mut GameState, eng: &mut EngineApi<'_>, slot: Id, message: RadioMessage) {
    let i = usize::from(slot);
    let team = g.players[i].as_ref().and_then(|p| to_bot_team(p.team));
    let pitch = g.bots.slots[i].as_ref().map(|b| b.profile.voice_pitch);
    let pos = eng.ent(eng.client_edict(slot)).map(|v| v.origin);
    if let (Some(team), Some(pitch), Some(pos)) = (team, pitch, pos) {
        let place = g
            .bots
            .nav_mesh
            .as_ref()
            .and_then(|m| m.get_place(pos))
            .map(ToString::to_string);
        let out = OutgoingRadio {
            message,
            place_name: place,
            chatter_event: None,
            formatted_callout: message.alias().to_string(),
        };
        dispatch_bot_radio(g, eng, slot, team, pos, pitch, &out);
    }
}

/// Weapons players can pick up: from the map, and those somebody lost.
fn lying_weapons(eng: &EngineApi<'_>) -> Vec<Lying> {
    let all = collect_ground_pickups(eng).0.into_iter();
    all.filter_map(|p| match p.kind {
        GroundPickupKind::Weapon(weapon) => Some(Lying { pos: p.pos, weapon }),
        _ => None,
    })
    .collect()
}

/// Something that breaks right above or below a ladder.
fn hatch(s: &Smarts, eng: &EngineApi<'_>, id: EdictId, me: &Me) -> Option<(Block, EdictId)> {
    let feet = me.feet().z;
    let on_way = |low: Vec3, high: Vec3| {
        let beside = me.pos.truncate().clamp(low.truncate(), high.truncate());
        let up = low.z - me.eye.z;
        let down = feet - high.z;
        beside.distance(me.pos.truncate()) < 20.0
            && ((-20.0..90.0).contains(&up) || (-6.0..60.0).contains(&down))
    };
    let known = |b: &&(Vec3, Vec3)| on_way(b.0, b.1);
    let (low, high) = *s.obstacles.breakables.iter().find(known)?;
    let middle = (low + high) * 0.5;
    let at = me.eye.clamp(low, high).lerp(middle, 0.1);
    let on = at + (at - me.eye).normalize_or_zero() * 4.0;
    let hit = eng.trace_line(me.eye, on, MoveFilter::NoMonsters, Some(id));
    let it = hit.ent.filter(|e| opens(eng, *e))?;
    let far = point_to_aabb_distance(me.pos, low, high);
    let door = false;
    Some((Block { at, far, door }, it))
}

/// A door or something breakable that the bot walks against.
fn blocked(
    s: &Smarts,
    eng: &EngineApi<'_>,
    id: EdictId,
    me: &Me,
    go: Vec2,
    last_door: Option<(EdictId, f64)>,
    to_ladder: Option<Vec2>,
) -> Option<(Block, EdictId)> {
    if to_ladder.is_some()
        && let Some(found) = hatch(s, eng, id, me)
    {
        return Some(found);
    }
    if go == Vec2::ZERO {
        return None;
    }
    let near = |boxes: &[(Vec3, Vec3)]| {
        boxes
            .iter()
            .any(|b| point_to_aabb_distance(me.pos, b.0, b.1) < 96.0)
    };
    if near(&s.obstacles.doors)
        && let Some((door, at, far, _)) =
            find_blocking_door(eng, id, me.pos, me.eye, go, last_door, eng.time())
    {
        return Some((
            Block {
                at,
                far,
                door: true,
            },
            door,
        ));
    }
    if !near(&s.obstacles.breakables) {
        return None;
    }
    // Beside a ladder the feet also go around it: what stands on its upper end counts as well.
    let ways = [Some(go), to_ladder.filter(|to| *to != Vec2::ZERO)];
    let door = false;
    ways.into_iter().flatten().find_map(|go| {
        let to = me.pos + (go * 100.0).extend(0.0);
        let (it, at, far) = find_blocking_breakable(eng, id, me.pos, me.eye, to, false)?;
        Some((Block { at, far, door }, it))
    })
}

/// One command of the bot in `slot`.
pub(super) fn command(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize, now: f32) {
    let slot_u8 = slot as u8;
    let id = eng.client_edict(slot_u8);
    let Some(team) = g.players[slot].as_ref().map(|p| p.team) else {
        return;
    };
    let Some(side) = side_of(team) else { return };
    let freeze = g.rules.is_freeze_period();
    let round = g.bots.smarts.round;
    let seed = u64::from(g.rng) << 8 ^ slot as u64 ^ u64::from(round) << 40;
    let Some(v) = eng.ent(id) else { return };
    let yaw = if freeze { v.angles.y } else { v.v_angle.y };

    // ---- The shop. ----
    let Some(b) = g.bots.slots[slot].as_mut() else {
        return;
    };
    let new = Body {
        mind: Mind::new(slot_u8, seed),
        shop: None,
        gift: None,
        again: None,
        round: u32::MAX,
        go: Vec2::ZERO,
    };
    let body = b.body.get_or_insert_with(|| {
        let mut new = new;
        new.mind.hand.set(yaw, 0.0);
        new
    });
    if body.round != round {
        body.round = round;
        body.shop = Some(now + 0.4 + Dice(seed).unit() * 1.4);
        (body.gift, body.again) = (Some(now + 2.2 + Dice(seed ^ 0x91f7).unit()), None);
        b.buy = crate::bot_buy::BuyState::default();
    }
    let due = |t: &mut Option<f32>| t.take_if(|t| now >= *t).is_some();
    let (first, gift, again) = (
        due(&mut body.shop),
        due(&mut body.gift),
        due(&mut body.again),
    );
    // Somebody else (a plugin) may have bought for it.
    if first && !b.buy.done() {
        b.buy.finish();
        shop::shop(g, eng, slot, side, &mut Dice(seed ^ 0x5409));
    }
    if again {
        shop::shop(g, eng, slot, side, &mut Dice(seed ^ 0x5409));
    }
    if gift
        && shop::give_to_mate(g, eng, slot, side)
        && let Some(body) = g.bots.slots[slot].as_mut().and_then(|b| b.body.as_mut())
    {
        body.again = Some(now + 0.7);
    }

    // ---- What it sees, and what it does then. ----
    let ordered = crate::bot_orders::think(&g.players[..], &mut g.bots, eng, slot_u8, eng.time());
    let (Some(v), Some(p)) = (eng.ent(id), g.players[slot].as_ref()) else {
        return;
    };
    let ducked = v.flags & FL_DUCKING != 0;
    let hand = p
        .active_item
        .and_then(|id| p.items.iter().flatten().find(|i| i.weapon.id == id));
    let me = Me {
        id: slot_u8,
        team: bot_team(side),
        pos: v.origin,
        eye: v.origin + v.view_ofs,
        vel: v.velocity,
        yaw: v.v_angle.y,
        pitch: v.v_angle.x,
        punch: v.punchangle,
        fov: if p.fov == 0 { 90.0 } else { p.fov as f32 },
        ground: v.flags & FL_ONGROUND != 0,
        ducked,
        ladder: (v.movetype == MOVETYPE_FLY)
            .then(|| find_touching_func_ladder(&g.bots.ladders, v.origin, ducked))
            .flatten(),
        health: p.health,
        armor: p.armor,
        helmet: p.kevlar == player::ArmorType::VestHelm,
        money: p.money,
        inv: build_inventory_snapshot(p),
        ready: p.next_attack <= 0.0 && hand.is_none_or(|i| i.weapon.next_primary_attack <= 0.0),
        reloading: hand.is_some_and(|i| i.weapon.in_reload),
        top: if v.max_speed > 1.0 {
            v.max_speed
        } else {
            250.0
        },
        bomb: p.has_c4,
        kit: p.has_defuser,
        vip: p.is_vip,
        in_site: p.signals.state() & SIGNAL_BOMB != 0,
        white: compute_flash_alpha(p, now),
    };
    let settings = &g.bots.settings;
    let frozen = v.flags & FL_FROZEN != 0 || settings.bot_stop || settings.bot_zombie;
    let walk = settings.bot_walk;
    let old = v.oldbuttons;
    let mut smarts = std::mem::take(&mut g.bots.smarts);
    let mut scratch = std::mem::take(&mut g.bots.smart_scratch);
    let mut act = Act {
        yaw,
        ..Act::default()
    };
    let mut door = None;
    if !freeze
        && !frozen
        && let (Some(map), Some(mesh), Some(b)) = (
            smarts.map.clone(),
            g.bots.nav_mesh.as_ref(),
            g.bots.slots[slot].as_mut(),
        )
        && let Some(body) = b.body.as_mut()
    {
        let block = blocked(
            &smarts,
            eng,
            id,
            &me,
            body.go,
            b.last_used_door,
            body.mind.to_ladder(&me),
        );
        let order = ordered
            .map(|o| Order {
                go: o.goal,
                look: o.look,
            })
            .or(b.goto_mark_goal.map(|to| Order {
                go: Some(to),
                look: None,
            }));
        if b.goto_mark_goal
            .is_some_and(|to| to.distance(me.feet()) < 50.0)
        {
            b.goto_mark_goal = None;
        }
        let ours = smarts
            .players
            .iter()
            .filter(|p| p.side == side && p.mate.id != slot_u8);
        let mates: Vec<Mate> = ours.map(|p| p.mate).collect();
        let theirs = smarts
            .players
            .iter()
            .filter(|p| p.side != side && !p.hidden);
        let others: Vec<Other> = theirs.map(|p| p.other).collect();
        let around = Around {
            world: &EngineNavWorld(eng),
            mesh,
            map: &map,
            round: &smarts.rounds[side],
            smokes: &smarts.smokes,
            noises: &smarts.noises,
            mates: &mates,
            others: &others,
            obstacles: &smarts.obstacles,
            lying: &smarts.lying,
            block: block.map(|b| b.0),
            order,
            skill: smarts.sides[side].skill,
        };
        act = body
            .mind
            .command(&me, &around, &mut smarts.crews[side], &mut scratch);
        body.go = act.way;
        if body.mind.settled() && !smarts.told {
            smarts.told = true;
            let map = eng.map_name();
            tracing::warn!(
                map,
                "bots find no way to walk on this map: they stand, look around and fight"
            );
        }
        door = block
            .filter(|(b, _)| b.door && act.hold_use)
            .map(|(_, door)| door);
    }
    g.bots.smarts = smarts;
    g.bots.smart_scratch = scratch;

    // ---- The hands of the game. ----
    // Who lets go of the key half ducked and has no room to get up stays half ducked, and with a
    // third of the speed: then it is held until the end of it.
    let half = eng.ent(id).is_some_and(|v| v.b_in_duck) && !me.ducked;
    let hold_duck = half && {
        let up = me.pos + Vec3::Z * 18.0;
        let mine = Some(id);
        let filter = MoveFilter::Normal;
        let hit = eng.trace_hull_ents(me.pos, up, Hull::Standing, filter, mine);
        hit.trace.fraction < 1.0
    };
    let (forward, right) = world_dir_to_move(act.go, act.yaw);
    let speed = act.go.length().min(1.0);
    let cmd = BotCmd {
        yaw_deg: act.yaw,
        pitch_deg: act.pitch,
        forward,
        right,
        attack: act.fire,
        secondary_attack: act.fire2,
        // Only a key that goes down jumps.
        jump: act.jump && old & IN_JUMP == 0,
        duck: act.duck || hold_duck,
        use_key: act.hold_use,
        reload: act.reload,
        walk: act.quiet || walk,
        desired_weapon: act.weapon.filter(|w| *w != BotWeapon::C4),
        want_c4: act.weapon == Some(BotWeapon::C4),
    };
    if !frozen && !freeze {
        select_desired_weapon(g, eng, slot_u8, &cmd);
    }
    let top = me.top * speed * if cmd.walk { WALK } else { 1.0 };
    let Some(b) = g.bots.slots[slot].as_mut() else {
        return;
    };
    let since = b.take_msec(now);
    // During the freeze time the command keeps its length: gravity takes the bot to the floor.
    let msec = if frozen && !freeze { 0 } else { since };
    let still = frozen || freeze;
    let buttons = if still { 0 } else { encode_buttons(&cmd) };
    b.cmd = cmd;
    b.last_buttons = buttons;
    b.cmd_tick_count = b.cmd_tick_count.saturating_add(1);
    b.on_ladder = me.ladder.is_some();
    if let Some(door) = door {
        b.last_used_door = Some((door, eng.time()));
    }
    let view = match still {
        true => Vec3::new(if freeze { 0.0 } else { me.pitch }, yaw, 0.0),
        false => Vec3::new(act.pitch, act.yaw, 0.0),
    };
    if let Some(v) = eng.ent_mut(id) {
        v.v_angle = view;
        v.angles = Vec3::new(-view.x / 3.0, view.y, 0.0);
    }
    let (forward, right) = if still {
        (0.0, 0.0)
    } else {
        (forward * top, right * top)
    };
    eng.run_player_move(slot_u8, view, forward, right, 0.0, buttons, 0, msec);
    if let Some(w) = act.drop.filter(|_| !still)
        && let Some(info) = crate::weapons::info::weapon_info(to_weapon_id(w))
    {
        crate::inventory::drop_player_item(g, eng, slot_u8, Some(info.entity_name));
    }
    if let Some(said) = act.say {
        say(g, eng, slot_u8, said);
    }
}
