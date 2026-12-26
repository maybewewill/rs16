//! The HUDs on the way back. While the past is kept, every change of what they show is written
//! down with the value before it; on the way back the changes are undone, the last one first,
//! and the clients are told. The bodies on the ground, which only the clients know, go the same
//! way.

use std::collections::VecDeque;

use cs_engine::{EngineApi, MsgDest};
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

use crate::entity::GameEntity;
use crate::player::{Player, Team};
use crate::{GameState, MAX_PLAYERS, messages};

/// Seconds between two corrections of the round clock, which the clients let run forwards.
const CLOCK_EVERY: f64 = 0.25;
/// The clients clean the ground some time after they are told to, so new bodies wait as long.
const BODIES_AFTER: f64 = 0.15;

/// What the HUD of a player and the line of that player on the scoreboard show.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    team: Team,
    frags: i32,
    deaths: i32,
    /// `ScoreAttrib`: dead, the bomb, the VIP, the kit.
    flags: u8,
    money: i32,
    health: u8,
    armor: i32,
    fov: u8,
    /// The weapon in the hands and its clip.
    weapon: Option<(u8, i32)>,
    /// Kind and number of the rounds for it.
    ammo: Option<(u8, i32)>,
}

impl Shown {
    fn of(p: &Player, health: f32) -> Self {
        let place = p.active_item.and_then(|id| p.find_item(id));
        let weapon = place.map(|(slot, i)| &p.items[slot][i].weapon);
        let ammo = weapon.and_then(|w| {
            let kind = u8::try_from(w.primary_ammo_type).ok()?;
            Some((kind, *p.ammo.get(usize::from(kind))?))
        });
        Self {
            team: p.team,
            frags: p.frags,
            deaths: p.deaths,
            flags: messages::score_flags(p),
            money: p.money,
            health: health.ceil().clamp(0.0, 255.0) as u8,
            armor: p.armor as i32,
            fov: p.fov,
            weapon: weapon.map(|w| (w.id as u8, w.clip)),
            ammo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Bomb {
    Carried,
    Dropped(Vec3),
    Planted(Vec3),
}

/// What everybody's HUD shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Board {
    terrorist_wins: i32,
    ct_wins: i32,
    /// Server time the round clock reaches 0:00.
    round_ends: f64,
    bomb: Bomb,
}

enum Before {
    Player(u8, Option<Shown>),
    Board(Board),
}

/// See the module.
#[derive(Default)]
pub(crate) struct HudPast {
    players: [Option<Shown>; MAX_PLAYERS],
    board: Option<Board>,
    /// The time of each change and what was shown before it.
    changes: VecDeque<(f64, Before)>,
    going_back: bool,
    next_clock: f64,
    /// When the bodies that still lie there are sent again, by the clients' clock.
    bodies_due: Option<f64>,
}

impl HudPast {
    /// Writes down what changed since the last call and forgets what is older than `oldest`.
    pub(crate) fn keep(&mut self, g: &GameState, eng: &EngineApi<'_>, oldest: f64) {
        let now = eng.time();
        for slot in 0..MAX_PLAYERS as u8 {
            let shown = shown_to(g, eng, slot);
            let last = &mut self.players[usize::from(slot)];
            if *last != shown {
                let before = std::mem::replace(last, shown);
                self.changes.push_back((now, Before::Player(slot, before)));
            }
        }
        let board = board(g, eng);
        if let Some(before) = self.board.replace(board)
            && before != board
        {
            self.changes.push_back((now, Before::Board(before)));
        }
        while self.changes.front().is_some_and(|c| c.0 < oldest) {
            self.changes.pop_front();
        }
    }

    /// Shows everybody what the HUDs showed at `time`, which only ever goes back.
    pub(crate) fn show(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, time: f64) {
        let (players, mut board) = (self.players, self.board);
        while self.changes.back().is_some_and(|c| c.0 > time) {
            match self.changes.pop_back() {
                Some((_, Before::Player(slot, shown))) => {
                    self.players[usize::from(slot)] = shown;
                }
                Some((_, Before::Board(shown))) => board = Some(shown),
                None => break,
            }
        }
        for slot in 0..MAX_PLAYERS as u8 {
            let index = usize::from(slot);
            if let Some(shown) = self.players[index]
                && players[index] != Some(shown)
            {
                tell_player(g, eng, slot, players[index], shown);
            }
        }
        if let Some(shown) = board {
            tell_board(g, eng, self.board, shown);
            if eng.clock() >= self.next_clock && !matches!(shown.bomb, Bomb::Planted(_)) {
                self.next_clock = eng.clock() + CLOCK_EVERY;
                let seconds = (shown.round_ends - time).clamp(0.0, f64::from(u16::MAX));
                eng.send_usermsg(MsgDest::All, &CsUserMsg::RoundTime(seconds as u16));
            }
        }
        self.board = board;

        let bodies = g.corpses.len();
        while g.corpses.last().is_some_and(|c| c.0 > time) {
            g.corpses.pop();
        }
        // The first step also takes the bullet holes and the blood away.
        if !self.going_back || g.corpses.len() != bodies && self.bodies_due.is_none() {
            crate::inventory::reset_decals(eng);
            self.bodies_due = Some(eng.clock() + BODIES_AFTER);
        }
        self.going_back = true;
        self.lay_bodies(g, eng);
    }

    /// The game goes on.
    pub(crate) fn arrived(&mut self) {
        self.going_back = false;
        self.next_clock = 0.0;
    }

    /// Sends the bodies again that a cleaned ground has lost, when it is time.
    pub(crate) fn lay_bodies(&mut self, g: &GameState, eng: &mut EngineApi<'_>) {
        if self.bodies_due.is_none_or(|due| eng.clock() < due) {
            return;
        }
        self.bodies_due = None;
        for (_, body) in &g.corpses {
            let mut body = body.clone();
            if let CsUserMsg::ClCorpse { time_diff, .. } = &mut body {
                // Long ago: it does not fall again.
                *time_diff = -1000;
            }
            messages::corpse(eng, body);
        }
    }
}

fn shown_to(g: &GameState, eng: &EngineApi<'_>, slot: u8) -> Option<Shown> {
    let p = g.players[usize::from(slot)].as_ref()?;
    let health = eng.ent(eng.client_edict(slot))?.health;
    Some(Shown::of(p, health))
}

fn board(g: &GameState, eng: &EngineApi<'_>) -> Board {
    let mut bomb = Bomb::Carried;
    let mut cursor = None;
    while let Some(id) = eng.find_by_classname(cursor, "grenade") {
        cursor = Some(id);
        let entity = eng.private::<Box<dyn GameEntity>>(id);
        if entity.is_some_and(|e| e.is_planted_live_c4()) {
            bomb = Bomb::Planted(eng.ent(id).map_or(Vec3::ZERO, |v| v.origin));
        }
    }
    if bomb == Bomb::Carried
        && g.rules.bomb_dropped
        && let Some(origin) = crate::inventory::dropped_bomb_origin(eng)
    {
        bomb = Bomb::Dropped(origin);
    }
    Board {
        terrorist_wins: g.num_terrorist_wins,
        ct_wins: g.num_ct_wins,
        round_ends: g.rules.round_remaining(0.0),
        bomb,
    }
}

fn tell_player(
    g: &GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
    before: Option<Shown>,
    now: Shown,
) {
    let new = |is_new: fn(&Shown, &Shown) -> bool| before.is_none_or(|b| is_new(&b, &now));
    let index = slot + 1;
    if new(|a, b| (a.team, a.frags, a.deaths) != (b.team, b.frags, b.deaths)) {
        let (frags, deaths) = (now.frags, now.deaths);
        messages::score_info_to(eng, MsgDest::All, u16::from(index), frags, deaths, now.team);
    }
    for (other, _) in g.players.iter().enumerate().filter(|(_, p)| p.is_some()) {
        if new(|a, b| a.team != b.team) {
            messages::team_info(eng, other as u8, index, now.team);
        }
        if new(|a, b| a.flags != b.flags) {
            messages::score_attrib_flags(eng, other as u8, index, now.flags);
        }
    }
    if new(|a, b| a.money != b.money) {
        messages::money(eng, slot, now.money);
    }
    if new(|a, b| a.health != b.health) {
        messages::health(eng, slot, now.health);
    }
    if new(|a, b| a.armor != b.armor) {
        let armor = CsUserMsg::Battery(now.armor as i16);
        eng.send_usermsg(MsgDest::One(slot), &armor);
    }
    if new(|a, b| a.fov != b.fov) {
        messages::send_fov(eng, slot, now.fov);
    }
    if new(|a, b| a.ammo != b.ammo)
        && let Some((kind, amount)) = now.ammo
    {
        messages::ammo_x(eng, slot, kind, amount.clamp(0, 255) as u8);
    }
    if new(|a, b| a.weapon != b.weapon) {
        match now.weapon {
            Some((id, clip)) => messages::cur_weapon(eng, slot, 1, id, clip as u8),
            None => messages::cur_weapon_dead(eng, slot),
        }
    }
}

fn tell_board(g: &GameState, eng: &mut EngineApi<'_>, before: Option<Board>, now: Board) {
    let Some(before) = before.filter(|b| *b != now) else {
        return;
    };
    let players = |team: Option<Team>| {
        let players = g.players.iter().enumerate();
        players
            .filter(|(_, p)| p.as_ref().is_some_and(|p| team.is_none_or(|t| p.team == t)))
            .map(|(slot, _)| slot as u8)
            .collect::<Vec<u8>>()
    };
    if (before.terrorist_wins, before.ct_wins) != (now.terrorist_wins, now.ct_wins) {
        for slot in players(None) {
            messages::team_score(eng, slot, Team::Terrorist, now.terrorist_wins);
            messages::team_score(eng, slot, Team::Ct, now.ct_wins);
        }
    }
    if before.bomb == now.bomb {
        return;
    }
    let (origin, planted, told) = match now.bomb {
        Bomb::Carried => {
            eng.send_usermsg(MsgDest::All, &CsUserMsg::BombPickup);
            (None, false, Vec::new())
        }
        Bomb::Dropped(origin) => (Some(origin), false, players(Some(Team::Terrorist))),
        Bomb::Planted(origin) => (Some(origin), true, players(None)),
    };
    if matches!(before.bomb, Bomb::Planted(_)) {
        // A planted bomb hides the round clock.
        eng.send_usermsg(MsgDest::All, &CsUserMsg::ShowTimer);
    }
    for slot in told {
        if let Some(origin) = origin {
            eng.send_usermsg(MsgDest::One(slot), &CsUserMsg::BombDrop { origin, planted });
        }
    }
}
