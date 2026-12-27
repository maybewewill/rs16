//! Game modes: who plays on which side, when it begins, who wins, and what happens to the dead.
//! One mode runs at a time. While it does, the ends of rounds are its own; when it stops, for
//! whatever reason, the game has them back.

use cs_mod_api::Permission::Entities;
use cs_mod_api::TeamKind;

use super::classes::{Plugins, lock, player_value};
use super::player_class;
use cs_game::weapons::WeaponId;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("mode_open", Entities, Load, |c| c.mode_open()),
    ("mode_side", Entities, Load, |c| c.mode_side()),
    ("mode_on_round", Entities, Load, |c| c.mode_func(On::Round)),
    ("mode_on_countdown", Entities, Load, |c| {
        c.mode_func(On::Countdown)
    }),
    ("mode_on_begin", Entities, Load, |c| c.mode_func(On::Begin)),
    ("mode_on_infect", Entities, Load, |c| {
        c.mode_func(On::Infect)
    }),
    ("mode_on_end", Entities, Load, |c| c.mode_func(On::End)),
    ("mode_start", Entities, Live, |c| c.mode_start()),
    ("mode_stop", Entities, Live, |c| c.mode_stop()),
    ("mode_running", Entities, Live, |c| c.mode_running()),
    ("mode_win", Entities, Live, |c| c.mode_win()),
    ("mode_put", Entities, Live, |c| c.mode_put()),
    ("mode_side_of", Entities, Live, |c| c.mode_side_of()),
    ("mode_players", Entities, Live, |c| c.mode_players()),
    ("end_round", Entities, Live, |c| c.end_round()),
];

/// How long before its end the time of the round is over for a mode: the game itself would let a
/// team win at the end.
const BEFORE_THE_END: f64 = 0.25;
/// From the end of a round to the next one, as in the game.
const NEXT_ROUND: f64 = 5.0;

#[derive(Clone, Copy)]
enum On {
    Round,
    Countdown,
    Begin,
    Infect,
    End,
}

#[derive(Clone)]
struct Side {
    name: String,
    /// The class of its players, of the same plugin.
    class: Option<String>,
    team: Option<Team>,
    /// How many players begin on it: a number, or a part of all below 1. The others begin on the
    /// first side that has 0 here.
    first: f32,
    /// What everybody reads and hears when it wins.
    text: String,
    sound: String,
}

struct Mode {
    mod_id: String,
    name: String,
    countdown: f64,
    time_wins: Option<String>,
    /// Seconds until the dead come back, 0 for never.
    respawn: f64,
    respawn_as: Option<String>,
    infect: bool,
    last_side_wins: bool,
    /// It starts with every map.
    auto: bool,
    /// The game ends rounds as usual.
    round_ends: bool,
    sides: Vec<Side>,
    /// See [`On`].
    funcs: [Vec<i32>; 5],
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// The round that ran when the mode was started: it belongs to the game.
    Before,
    /// The round has not begun for the players yet.
    Waiting,
    Countdown {
        end: f64,
        said: i32,
    },
    Play,
    Over,
}

struct Running {
    mod_id: String,
    name: String,
    phase: Phase,
    /// The sides of the players in this round.
    sides: BTreeMap<u8, String>,
    /// When the dead come back.
    dead: BTreeMap<u8, f64>,
    time_over: bool,
    /// The mode itself ends the round just now.
    ending: bool,
    /// The game went back: the teams may be those from before the sides were made.
    went_back: bool,
}

#[derive(Default)]
pub(in crate::server_host) struct Modes {
    all: Vec<Mode>,
    now: Option<Running>,
    /// The next round has to begin at once, because a mode has started or stopped.
    restart: bool,
    calls: Vec<(String, i32, Vec<LiveValue>)>,
}

/// What the end of a round looks like.
#[derive(Default)]
struct End {
    side: Option<String>,
    team: Option<Team>,
    text: String,
    sound: String,
}

impl Mode {
    fn side(&self, name: &str) -> Option<&Side> {
        self.sides.iter().find(|s| s.name == name)
    }

    /// The side for those who are not chosen for another one.
    fn usual(&self) -> Option<&Side> {
        let mut sides = self.sides.iter();
        sides.find(|s| s.first == 0.0).or(self.sides.first())
    }

    /// Where a player who comes back, or comes late, belongs.
    fn after_death<'a>(&'a self, was: Option<&'a str>) -> Option<&'a str> {
        let usual = || self.usual().map(|s| s.name.as_str());
        self.respawn_as.as_deref().or(was).or_else(usual)
    }

    /// A name of a side that is nowhere.
    fn unknown_side(&self) -> Option<&str> {
        let names = [&self.time_wins, &self.respawn_as];
        let mut names = names.into_iter().flatten();
        names.find(|n| self.side(n).is_none()).map(String::as_str)
    }

    fn end(&self, side: Option<&str>) -> End {
        match side.and_then(|name| self.side(name)) {
            Some(side) => End {
                side: Some(side.name.clone()),
                team: side.team,
                text: side.text.clone(),
                sound: side.sound.clone(),
            },
            None => End::default(),
        }
    }
}

impl Running {
    fn new(mode: &Mode) -> Self {
        Self {
            mod_id: mode.mod_id.clone(),
            name: mode.name.clone(),
            phase: Phase::Before,
            sides: BTreeMap::new(),
            dead: BTreeMap::new(),
            time_over: false,
            ending: false,
            went_back: false,
        }
    }
}

impl Modes {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.all.retain(|m| m.mod_id != mod_id);
        self.calls.retain(|(owner, ..)| owner != mod_id);
        if self.now.take_if(|now| now.mod_id == mod_id).is_some() {
            self.restart = true;
        }
    }

    pub fn client_left(&mut self, slot: u8) {
        if let Some(now) = &mut self.now {
            now.sides.remove(&slot);
            now.dead.remove(&slot);
        }
    }

    pub fn map_end(&mut self) {
        self.now = None;
        self.restart = false;
        self.calls.clear();
    }

    pub fn map_start(&mut self) {
        self.now = self.all.iter().find(|m| m.auto).map(Running::new);
    }

    /// The game goes back, the sides do not.
    pub fn went_back(&mut self) {
        if let Some(now) = &mut self.now {
            now.went_back = true;
        }
    }

    /// The teams that the players on the sides must have, once after the game went back.
    fn teams_again(&mut self) -> Vec<(u8, Team)> {
        let went_back = |now: &mut Running| std::mem::take(&mut now.went_back);
        if !self.now.as_mut().is_some_and(went_back) {
            return Vec::new();
        }
        let Some((mode, now)) = self.mode() else {
            return Vec::new();
        };
        let team = |(slot, side): (&u8, &String)| Some((*slot, mode.side(side)?.team?));
        now.sides.iter().filter_map(team).collect()
    }

    fn mode(&self) -> Option<(&Mode, &Running)> {
        let now = self.now.as_ref()?;
        let mut all = self.all.iter();
        let mode = all.find(|m| m.mod_id == now.mod_id && m.name == now.name)?;
        Some((mode, now))
    }

    fn tell(&mut self, on: On, args: Vec<LiveValue>) {
        let Some((mode, _)) = self.mode() else {
            return;
        };
        let funcs = mode.funcs[on as usize].iter();
        let calls: Vec<_> = funcs
            .map(|cb| (mode.mod_id.clone(), *cb, args.clone()))
            .collect();
        self.calls.extend(calls);
    }

    fn holds_round(&self, g: &GameState) -> bool {
        let holds = |(mode, now): (&Mode, &Running)| !mode.round_ends && now.phase != Phase::Before;
        g.rules.game_started() && self.mode().is_some_and(holds)
    }

    fn stops_end(&mut self, g: &GameState) -> bool {
        let holds = self.holds_round(g);
        match &mut self.now {
            Some(now) if holds && !now.ending => {
                now.time_over = true;
                true
            }
            _ => false,
        }
    }

    fn is_peace(&self) -> bool {
        self.mode().is_some_and(|(mode, now)| {
            let early = matches!(now.phase, Phase::Waiting | Phase::Countdown { .. });
            early && mode.sides.len() > 1
        })
    }

    /// Whether this attacker cannot hurt the victim now: nobody can before the sides are made, and
    /// in an infection nobody hurts their own side, whatever `mp_friendlyfire` says.
    fn spares(&self, victim: u8, attacker: u8) -> bool {
        let own_side = self.mode().is_some_and(|(mode, now)| {
            let side = now.sides.get(&victim);
            mode.infect && side.is_some() && side == now.sides.get(&attacker)
        });
        self.is_peace() || own_side
    }

    /// The side that takes the victim over instead of killing them.
    fn infects(&self, victim: u8, killer: u8) -> Option<String> {
        let (mode, now) = self.mode()?;
        let (from, to) = (now.sides.get(&victim)?, now.sides.get(&killer)?);
        let takes = mode.infect && now.phase == Phase::Play && from != to;
        (takes && mode.side(to)?.first > 0.0).then(|| to.clone())
    }
}

fn kind(team: Team) -> TeamKind {
    match team {
        Team::Terrorist => TeamKind::Terrorist,
        Team::Ct => TeamKind::Ct,
        Team::Spectator => TeamKind::Spectator,
        _ => TeamKind::Unassigned,
    }
}

/// True when the player was in another team.
fn set_team(g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8, team: Team) -> bool {
    let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    let Some(model) = player
        .filter(|p| p.team != team)
        .map(|p| p.custom_model.clone())
    else {
        return false;
    };
    cs_hooks::set_player_team(g, eng, slot, kind(team), None);
    // The new team came with its own model.
    if let Some(model) = model {
        cs_hooks::set_player_model(g, eng, slot, &model);
    }
    true
}

/// Puts a player on a side of the mode that runs: into its team and its class.
fn put(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
    to: &str,
) {
    let team = {
        let classes = &mut lock(core_arc).classes;
        let Some((mode, _)) = classes.modes.mode() else {
            return;
        };
        let Some(side) = mode.side(to).cloned() else {
            return;
        };
        let mod_id = mode.mod_id.clone();
        let of_sides: Vec<String> = mode.sides.iter().filter_map(|s| s.class.clone()).collect();
        if let Some(now) = &mut classes.modes.now {
            now.sides.insert(slot, side.name);
            now.dead.remove(&slot);
        }
        let all = &mut classes.player_classes;
        match &side.class {
            Some(class) => all.enter(slot, (&mod_id, class)),
            None if of_sides.iter().any(|c| all.is(slot, (&mod_id, c))) => {
                all.leave(slot);
            }
            None => {}
        }
        side.team
    };
    let changed = team.is_some_and(|team| set_team(g, eng, slot, team));
    player_class::apply(core_arc, g, eng, slot);
    let core = lock(core_arc);
    let classes = &core.classes.player_classes;
    let pistols = [WeaponId::Usp, WeaponId::Glock18].map(|id| classes.allows(slot, id as u8));
    drop(core);
    if changed && pistols == [true, true] {
        cs_hooks::change_team_pistol(g, eng, slot);
    }
}

/// Those who play: in a team, dead or alive.
fn playing(g: &GameState, eng: &EngineApi<'_>) -> Vec<u8> {
    let plays = |slot: &u8| {
        let player = g.players.get(usize::from(*slot)).and_then(Option::as_ref);
        eng.is_client_active(*slot)
            && player.is_some_and(|p| matches!(p.team, Team::Terrorist | Team::Ct))
    };
    (0..eng.max_clients()).filter(plays).collect()
}

/// Mixes the slots, each order as likely as the others, and not the same after each start of the
/// server.
fn shuffle(core: &mut ServerModHostCore, now: f64, slots: &mut [u8]) {
    for i in (1..slots.len()).rev() {
        let other = (core.next_call_rng_seed() ^ now.to_bits()) % (i as u64 + 1);
        slots.swap(i, other as usize);
    }
}

/// Before the players of a new round come back to life.
pub(super) fn round_starts(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
) {
    let mut slots = playing(g, eng);
    let (left, mix) = {
        let mut core = lock(core_arc);
        let classes = &mut core.classes;
        let Some((mode, now)) = classes.modes.mode() else {
            return;
        };
        let mod_id = mode.mod_id.clone();
        let of_sides: Vec<String> = mode.sides.iter().filter_map(|s| s.class.clone()).collect();
        let has_side = |slot: &u8| now.sides.contains_key(slot);
        let in_side: Vec<u8> = slots.iter().copied().filter(has_side).collect();
        // The sides are made later. Until then both teams have as many players, because one
        // team alone has not enough places to start from.
        let mix = !in_side.is_empty() && mode.sides.iter().any(|s| s.team.is_some());
        let all = &mut classes.player_classes;
        let mut left = Vec::new();
        for slot in in_side {
            if of_sides.iter().any(|c| all.is(slot, (&mod_id, c))) && all.leave(slot) {
                left.push(slot);
            }
        }
        if let Some(now) = &mut classes.modes.now {
            now.sides.clear();
            now.dead.clear();
            now.time_over = false;
            now.phase = Phase::Waiting;
        }
        classes.modes.tell(On::Round, Vec::new());
        shuffle(&mut core, eng.clock(), &mut slots);
        (left, mix)
    };
    if mix {
        for (n, slot) in slots.into_iter().enumerate() {
            let team = [Team::Terrorist, Team::Ct][n % 2];
            set_team(g, eng, slot, team);
        }
    }
    // After the team: the pistol that comes back is the one of the team.
    for slot in left {
        player_class::apply(core_arc, g, eng, slot);
    }
}

/// Whether the game must not look for a winner now.
pub(in crate::server_host) fn holds_round(
    core: &Arc<Mutex<ServerModHostCore>>,
    g: &GameState,
) -> bool {
    lock(core).classes.modes.holds_round(g)
}

/// The game wants to end the round. True when the mode does not let it.
pub(in crate::server_host) fn stops_end(
    core: &Arc<Mutex<ServerModHostCore>>,
    g: &GameState,
) -> bool {
    lock(core).classes.modes.stops_end(g)
}

/// Whether the attacker, another player, cannot hurt the victim now.
pub(in crate::server_host) fn spares(
    core: &Arc<Mutex<ServerModHostCore>>,
    victim: u8,
    attacker: u8,
) -> bool {
    lock(core).classes.modes.spares(victim, attacker)
}

/// Somebody would die now. True when they change the side instead.
pub(in crate::server_host) fn infected(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    victim: u8,
    killer: Option<u8>,
) -> bool {
    let killer = killer.filter(|k| *k != victim);
    let to = killer.and_then(|k| lock(core_arc).classes.modes.infects(victim, k));
    let Some((killer, to)) = killer.zip(to) else {
        return false;
    };
    let args = vec![player_value(victim), player_value(killer)];
    lock(core_arc).classes.modes.tell(On::Infect, args);
    put(core_arc, g, eng, victim, &to);
    cs_hooks::count_infection(g, eng, killer, victim);
    true
}

/// Ends the round with a winner, or with nobody. False when another plugin does not let it end.
fn finish(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    end: End,
) -> bool {
    let set = |ending: bool, phase: Phase| {
        let now = &mut lock(core_arc).classes.modes.now;
        now.as_mut().map(|now| {
            now.ending = ending;
            std::mem::replace(&mut now.phase, phase)
        })
    };
    let before = set(true, Phase::Over);
    let ended = cs_hooks::end_round(g, eng, end.team, &end.text, NEXT_ROUND);
    set(false, before.filter(|_| !ended).unwrap_or(Phase::Over));
    if !ended {
        return false;
    }
    for slot in 0..eng.max_clients() {
        if eng.is_client_active(slot) && !eng.is_fake_client(slot) && !end.sound.is_empty() {
            eng.stufftext(slot, &format!("spk \"{}\"\n", end.sound));
        }
    }
    let winner = end.side.map_or(LiveValue::None, LiveValue::Text);
    lock(core_arc).classes.modes.tell(On::End, vec![winner]);
    true
}

/// What the mode has to do in this frame.
enum Step {
    Nothing,
    /// A number for the middle of the screen, when the plugin does not show it itself.
    Say(String),
    /// These players come to these sides.
    Put(Vec<(u8, String)>),
    Respawn(Vec<(u8, Option<String>)>),
    End(End),
}

pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let Some(g) = game else {
        return;
    };
    if eng.going_back().is_some() {
        return;
    }
    let calls = {
        let modes = &mut lock(core_arc).classes.modes;
        if modes.now.is_none() && modes.calls.is_empty() && !modes.restart {
            return;
        }
        if std::mem::take(&mut modes.restart) && g.rules.game_started() {
            eng.set_cvar("sv_restartround", "1");
        }
        std::mem::take(&mut modes.calls)
    };
    if !calls.is_empty() {
        let mut plugins = Plugins::new(core_arc, Some(&mut *g), eng);
        for (mod_id, cb, args) in calls {
            plugins.call(&mod_id, cb, false, &args);
        }
    }
    if !g.rules.game_started() {
        return;
    }
    let teams = lock(core_arc).classes.modes.teams_again();
    let step = next_step(&mut lock(core_arc), g, eng);
    with_hooks(core_arc, Some(g), eng, |g, eng| {
        let Some(g) = g else {
            return;
        };
        for (slot, team) in teams {
            set_team(g, eng, slot, team);
        }
        match step {
            Step::Nothing => {}
            Step::Say(text) => {
                for slot in 0..eng.max_clients() {
                    if eng.is_client_active(slot) && !eng.is_fake_client(slot) {
                        eng.center_print(slot, &text);
                    }
                }
            }
            Step::Put(all) => {
                for (slot, side) in all {
                    put(core_arc, g, eng, slot, &side);
                }
            }
            Step::Respawn(all) => {
                for (slot, side) in all {
                    cs_hooks::bring_back(g, eng, slot);
                    if let Some(side) = side {
                        put(core_arc, g, eng, slot, &side);
                    }
                }
            }
            Step::End(end) => {
                finish(core_arc, g, eng, end);
            }
        }
    });
}

fn next_step(core: &mut ServerModHostCore, g: &GameState, eng: &EngineApi<'_>) -> Step {
    use cs_game::rules::WinStatus;

    let time = eng.time();
    let Some((mode, now)) = core.classes.modes.mode() else {
        return Step::Nothing;
    };
    let status = g.rules.win_status();
    if now.phase == Phase::Over && status == WinStatus::None {
        // The game went back to before the end of the round.
        if let Some(now) = &mut core.classes.modes.now {
            now.time_over = false;
        }
        return set_phase(core, Phase::Play);
    }
    if matches!(now.phase, Phase::Before | Phase::Over) {
        return Step::Nothing;
    }
    if status != WinStatus::None {
        // The game has ended the round, with `round_ends` for instance.
        let team = match status {
            WinStatus::Terrorists => Some(Team::Terrorist),
            WinStatus::Cts => Some(Team::Ct),
            _ => None,
        };
        let mut sides = mode.sides.iter();
        let side = sides.find(|s| team.is_some() && s.team == team);
        let winner = side.map_or(LiveValue::None, |s| s.name.clone().into());
        if let Some(now) = &mut core.classes.modes.now {
            now.phase = Phase::Over;
        }
        core.classes.modes.tell(On::End, vec![winner]);
        return Step::Nothing;
    }
    let left = g.rules.round_remaining(time);
    if now.time_over || (!g.rules.is_freeze_period() && left < BEFORE_THE_END) {
        return match mode.round_ends {
            true => Step::Nothing,
            false => Step::End(mode.end(mode.time_wins.as_deref())),
        };
    }
    match now.phase {
        Phase::Waiting if !g.rules.is_freeze_period() => {
            let end = eng.clock() + mode.countdown;
            set_phase(core, Phase::Countdown { end, said: 0 })
        }
        Phase::Before | Phase::Waiting | Phase::Over => Step::Nothing,
        Phase::Countdown { end, said } => {
            let left = (end - eng.clock()).ceil() as i32;
            if left <= 0 {
                return begin(core, g, eng);
            }
            if left == said {
                return Step::Nothing;
            }
            let shows = !mode.funcs[On::Countdown as usize].is_empty();
            let text = format!("{}: {left}", mode.name);
            set_phase(core, Phase::Countdown { end, said: left });
            core.classes.modes.tell(On::Countdown, vec![left.into()]);
            if shows {
                Step::Nothing
            } else {
                Step::Say(text)
            }
        }
        Phase::Play => play(core, g, eng),
    }
}

fn set_phase(core: &mut ServerModHostCore, phase: Phase) -> Step {
    if let Some(now) = &mut core.classes.modes.now {
        now.phase = phase;
    }
    Step::Nothing
}

/// The countdown is over: who is on which side.
fn begin(core: &mut ServerModHostCore, g: &GameState, eng: &EngineApi<'_>) -> Step {
    let mut slots = playing(g, eng);
    slots.retain(|slot| cs_hooks::is_player_alive(g, eng, *slot));
    let Some((mode, now)) = core.classes.modes.mode() else {
        return Step::Nothing;
    };
    if let Some(side) = mode.unknown_side() {
        warn!(
            "[{}] the mode `{}` has no side `{side}`: it does not start",
            mode.mod_id, mode.name
        );
        core.classes.modes.now = None;
        core.classes.modes.restart = true;
        return Step::Nothing;
    }
    if slots.len() < mode.sides.len() {
        // Not enough players yet.
        let end = eng.clock() + 1.0;
        return set_phase(core, Phase::Countdown { end, said: 1 });
    }
    let sides = mode.sides.clone();
    let usual = mode.usual().map(|s| s.name.clone());
    let count = slots.len();
    // Whom the plugin has put on a side during the countdown stays there.
    let chosen: Vec<String> = slots
        .extract_if(.., |slot| now.sides.contains_key(slot))
        .map(|slot| now.sides[&slot].clone())
        .collect();
    shuffle(core, eng.clock(), &mut slots);
    let mut slots = slots.into_iter();
    let mut all = Vec::new();
    for side in sides.iter().filter(|s| s.first > 0.0) {
        let part = match side.first < 1.0 {
            true => (count as f32 * side.first).round().max(1.0),
            false => side.first,
        };
        let there = chosen.iter().filter(|name| **name == side.name).count();
        // Somebody has to be left for the others.
        let left = usize::from(chosen.len() == there);
        let part = (part as usize).saturating_sub(there);
        let part = part.min(slots.len().saturating_sub(left));
        all.extend(slots.by_ref().take(part).map(|s| (s, side.name.clone())));
    }
    if let Some(usual) = usual {
        all.extend(slots.map(|s| (s, usual.clone())));
    }
    set_phase(core, Phase::Play);
    core.classes.modes.tell(On::Begin, Vec::new());
    Step::Put(all)
}

fn play(core: &mut ServerModHostCore, g: &GameState, eng: &EngineApi<'_>) -> Step {
    let time = eng.clock();
    let slots = playing(g, eng);
    let classes = &mut core.classes;
    let Some((mode, _)) = classes.modes.mode() else {
        return Step::Nothing;
    };
    let (respawn, last_side_wins) = (mode.respawn, mode.last_side_wins);
    let to = |was: Option<&String>| {
        mode.after_death(was.map(String::as_str))
            .map(str::to_string)
    };
    let Some(now) = classes.modes.now.as_ref() else {
        return Step::Nothing;
    };
    let (mut late, mut back, mut dead) = (Vec::new(), Vec::new(), now.dead.clone());
    // The sides that still have somebody.
    let mut there = BTreeSet::new();
    for slot in slots {
        let side = now.sides.get(&slot);
        if cs_hooks::is_player_alive(g, eng, slot) {
            dead.remove(&slot);
            match side {
                Some(side) => {
                    there.insert(side.clone());
                }
                None => late.extend(to(None).map(|side| (slot, side))),
            }
        } else if respawn > 0.0 {
            there.extend(to(side));
            if *dead.entry(slot).or_insert(time + respawn) <= time {
                back.push((slot, to(side)));
            }
        }
    }
    let end = (mode.sides.len() > 1 && last_side_wins && there.len() < 2 && late.is_empty())
        .then(|| mode.end(there.first().map(String::as_str)));
    if let Some(now) = &mut classes.modes.now {
        now.dead = dead;
    }
    match end {
        Some(end) => Step::End(end),
        None if !late.is_empty() => Step::Put(late),
        None if !back.is_empty() => Step::Respawn(back),
        None => Step::Nothing,
    }
}

impl Call<'_, '_> {
    fn text_or_none(&self, at: usize) -> Result<Option<String>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.text(at).map(Some),
        }
    }

    /// A sound of the server, or an empty text when it is left out.
    fn sound(&self, at: usize) -> Result<String, LiveError> {
        let Some(file) = self.text_or_none(at)? else {
            return Ok(String::new());
        };
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-/.".contains(&b);
        match file.len() <= 57 && file.ends_with(".wav") && file.bytes().all(plain) {
            true => Ok(file),
            false => Err(self.wrong(at, "a file in sound/, like \"radio/ctwin.wav\"")),
        }
    }

    /// `name, countdown, time_wins, respawn, respawn_as, infect, last_side_wins, auto, round_ends`
    fn mode_open(&mut self) -> Answer {
        let name = self.text(0)?;
        if name.is_empty() || name.len() > 48 {
            return Err(self.wrong(0, "a name of 1 to 48 bytes"));
        }
        let seconds = |at: usize, usual: f32| match self.number_or(at, usual)? {
            x if (0.0..=600.0).contains(&x) => Ok(f64::from(x)),
            _ => Err(self.wrong(at, "a time from 0 to 600 seconds")),
        };
        let mode = Mode {
            mod_id: self.mod_id.to_string(),
            name: name.clone(),
            countdown: seconds(1, 10.0)?,
            time_wins: self.text_or_none(2)?,
            respawn: seconds(3, 0.0)?,
            respawn_as: self.text_or_none(4)?,
            infect: self.yes(5)?,
            last_side_wins: *self.arg(6) == LiveValue::None || self.yes(6)?,
            auto: self.yes(7)?,
            round_ends: self.yes(8)?,
            sides: Vec::new(),
            funcs: Default::default(),
        };
        self.classes(|c| {
            let modes = &mut c.modes;
            let twice = |m: &Mode| m.mod_id == mode.mod_id && m.name == name;
            if modes.all.iter().any(twice) {
                return Err(LiveError::value(format!(
                    "this plugin has a mode `{name}` already"
                )));
            }
            let first = modes.now.as_ref().map(|now| now.name.clone());
            let auto = mode.auto.then(|| Running::new(&mode));
            modes.all.push(mode);
            match (auto, first) {
                (Some(_), Some(first)) => Err(LiveError::value(format!(
                    "the mode `{first}` runs already, so `{name}` does not start"
                ))),
                (Some(now), None) => {
                    modes.now = Some(now);
                    modes.restart = true;
                    Ok(LiveValue::None)
                }
                _ => Ok(LiveValue::None),
            }
        })
    }

    /// The mode of this plugin that the call names.
    fn mode<R>(&self, f: impl FnOnce(&mut Mode) -> R) -> Result<R, LiveError> {
        let name = self.text(0)?;
        self.classes(|c| {
            let mut all = c.modes.all.iter_mut();
            let mode = all.find(|m| m.name == name && m.mod_id == self.mod_id);
            let none = || LiveError::value(format!("this plugin has no mode `{name}`"));
            mode.map(f).ok_or_else(none)
        })
    }

    /// `mode, name, class, team, first, text, sound`
    fn mode_side(&mut self) -> Answer {
        let side = Side {
            name: self.text(1)?,
            class: self.text_or_none(2)?,
            team: self.team(3)?,
            first: self.number_or(4, 0.0)?,
            text: self.text_or_none(5)?.unwrap_or_default(),
            sound: self.sound(6)?,
        };
        if side.name.is_empty() {
            return Err(self.wrong(1, "a name"));
        }
        if !(0.0..=32.0).contains(&side.first) {
            return Err(self.wrong(4, "a number of players, or a part of them like 0.25"));
        }
        if let Some(class) = &side.class
            && !self.classes(|c| c.player_classes.exists((self.mod_id, class)))
        {
            return Err(LiveError::value(format!(
                "this plugin has no class `{class}`"
            )));
        }
        let sound = side.sound.clone();
        self.mode(|mode| {
            let twice = mode.side(&side.name).is_some();
            if !twice {
                mode.sides.push(side);
            }
            !twice
        })?
        .then_some(())
        .ok_or_else(|| LiveError::value("the mode has a side with this name already"))?;
        if !sound.is_empty() && !self.classes(|c| c.trial) {
            cs_hooks::precache_plugin_sound(self.eng, &sound);
            let wanted = (self.mod_id.to_string(), sound);
            lock(self.core).init_sounds.push(wanted);
        }
        Ok(LiveValue::None)
    }

    /// `mode, func`
    fn mode_func(&mut self, on: On) -> Answer {
        let cb = self.func(1)?;
        self.mode(|m| m.funcs[on as usize].push(cb))
            .map(|()| cb.into())
    }

    fn mode_start(&mut self) -> Answer {
        let unknown = self.mode(|m| m.unknown_side().map(str::to_string))?;
        if let Some(side) = unknown {
            return Err(LiveError::value(format!("the mode has no side `{side}`")));
        }
        let new = self.mode(|m| Running::new(m))?;
        if (self.the_game()).is_some_and(|g| !g.rules.game_started()) {
            info!(
                "[{}] the mode `{}` waits: the first round begins when both teams have a player",
                self.mod_id, new.name
            );
        }
        self.classes(|c| match &c.modes.now {
            Some(now) if (&now.mod_id, &now.name) != (&new.mod_id, &new.name) => {
                Err(LiveError::value(format!(
                    "the mode `{}` of the plugin `{}` runs already",
                    now.name, now.mod_id
                )))
            }
            Some(_) => Ok(LiveValue::None),
            None => {
                c.modes.now = Some(new);
                c.modes.restart = true;
                Ok(LiveValue::None)
            }
        })
    }

    /// Whether the mode that the call names runs now.
    fn runs(&self) -> Result<bool, LiveError> {
        let name = self.mode(|m| m.name.clone())?;
        Ok(self.classes(|c| {
            let now = c.modes.now.as_ref();
            now.is_some_and(|now| now.name == name && now.mod_id == self.mod_id)
        }))
    }

    fn must_run(&self) -> Result<(), LiveError> {
        match self.runs()? {
            true => Ok(()),
            false => Err(LiveError::value("this mode does not run now")),
        }
    }

    /// `mode`: false when it did not run.
    fn mode_stop(&mut self) -> Answer {
        let runs = self.runs()?;
        if !runs {
            return Ok(false.into());
        }
        let left: Vec<u8> = self.classes(|c| {
            let of_sides: Vec<String> = c.modes.mode().map_or_else(Vec::new, |(mode, _)| {
                mode.sides.iter().filter_map(|s| s.class.clone()).collect()
            });
            let sides = c.modes.now.take().map(|now| now.sides).unwrap_or_default();
            c.modes.restart = true;
            let all = &mut c.player_classes;
            let mut slots: Vec<u8> = sides.into_keys().collect();
            slots.retain(|slot| {
                of_sides.iter().any(|c| all.is(*slot, (self.mod_id, c))) && all.leave(*slot)
            });
            slots
        });
        left.into_iter().for_each(|slot| self.class_apply(slot));
        Ok(true.into())
    }

    fn mode_running(&mut self) -> Answer {
        self.runs().map(Into::into)
    }

    /// `mode, side, text, sound`: ends the round.
    fn mode_win(&mut self) -> Answer {
        self.must_run()?;
        let side = self.text_or_none(1)?;
        let mut end = self.mode(|m| match &side {
            Some(name) if m.side(name).is_none() => {
                Err(LiveError::value(format!("the mode has no side `{name}`")))
            }
            _ => Ok(m.end(side.as_deref())),
        })??;
        if let Some(text) = self.text_or_none(2)? {
            end.text = text;
        }
        let sound = self.sound(3)?;
        if !sound.is_empty() {
            end.sound = sound;
        }
        let over = self.classes(|c| {
            let now = c.modes.now.as_ref();
            now.is_none_or(|now| matches!(now.phase, Phase::Before | Phase::Over))
        });
        if over {
            return Ok(false.into());
        }
        self.touched.all = true;
        self.the_game();
        let ended = with_hooks(self.core, self.game.as_deref_mut(), self.eng, |g, eng| {
            g.is_some_and(|g| finish(self.core, g, eng, end))
        });
        Ok(ended.into())
    }

    /// `winner, text`: ends the round of the game. The winner has the number of the hook
    /// `round_end`; without one it is a draw. A running game mode ends its rounds itself, with
    /// `mode_win`.
    fn end_round(&mut self) -> Answer {
        let winner = match self.arg(0) {
            LiveValue::Int(0) => None,
            _ => self.team(0).map_err(|_| {
                LiveError::value("the winner is \"t\", \"ct\", 1 or 2, or 0 or None for a draw")
            })?,
        };
        let text = self.text_or_none(1)?.unwrap_or_default();
        self.touched.all = true;
        self.the_game();
        let ended = with_hooks(self.core, self.game.as_deref_mut(), self.eng, |g, eng| {
            g.is_some_and(|g| {
                !holds_round(self.core, g) && cs_hooks::end_round(g, eng, winner, &text, NEXT_ROUND)
            })
        });
        Ok(ended.into())
    }

    /// `mode, player, side`
    fn mode_put(&mut self) -> Answer {
        self.must_run()?;
        let (slot, side) = (self.player(1)?, self.text(2)?);
        if self.mode(|m| m.side(&side).is_none())? {
            return Err(LiveError::value(format!("the mode has no side `{side}`")));
        }
        self.touched.all = true;
        self.the_game();
        with_hooks(self.core, self.game.as_deref_mut(), self.eng, |g, eng| {
            if let Some(g) = g {
                put(self.core, g, eng, slot, &side);
            }
        });
        Ok(LiveValue::None)
    }

    /// `mode, player`: nothing before the sides are made.
    fn mode_side_of(&mut self) -> Answer {
        let slot = self.player(1)?;
        let runs = self.runs()?;
        let side = self.classes(|c| {
            let now = c.modes.now.as_ref().filter(|_| runs);
            now.and_then(|now| now.sides.get(&slot).cloned())
        });
        Ok(side.map_or(LiveValue::None, LiveValue::Text))
    }

    /// `mode, side`: the living players of a side, or of all.
    fn mode_players(&mut self) -> Answer {
        let side = self.text_or_none(1)?;
        let runs = self.runs()?;
        let sides = self.classes(|c| {
            let now = c.modes.now.as_ref().filter(|_| runs);
            now.map(|now| now.sides.clone()).unwrap_or_default()
        });
        let Some(g) = self.the_game() else {
            return Ok(LiveValue::List(Vec::new()));
        };
        let mut all = sides.into_iter().filter(|(slot, name)| {
            cs_hooks::is_player_alive(g, self.eng, *slot)
                && side.as_ref().is_none_or(|side| side == name)
        });
        Ok(LiveValue::List(
            all.by_ref().map(|(slot, _)| player_value(slot)).collect(),
        ))
    }
}
