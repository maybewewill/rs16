//! Orders for bots from outside: a plugin, or a player who commands them. They stand above both
//! brains and reach only the legs and the look: a bot under an order still shoots at enemies it
//! sees. An order ends when it is taken back, with the death of the bot, with the round, and when
//! the player it is about is dead or gone.

use cs_bot::tactics::{BotTacticalState, TacticalDecision};
use cs_engine::{EngineApi, MoveFilter};
use glam::Vec3;

use crate::GameState;
use crate::bots::BotManager;
use crate::player::{self, Player};
use crate::teams::JoinState;

/// What a bot is told to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BotOrder {
    /// Go there, then stay.
    Go(Vec3),
    /// Watch from there; here without a place.
    Hold(Option<Vec3>),
    /// Go after the enemy in this slot until they are dead.
    Attack(u8),
    /// Stay near the player in this slot.
    Follow(u8),
}

/// An order the bot has taken.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TakenOrder {
    order: BotOrder,
    /// The connection of the player it is about: the slot may have another one later.
    userid: i32,
    /// At the place, or near the leader.
    there: bool,
    /// Where it watches: the yaw, until when, and how many it had.
    watch: (f32, f64, u32),
}

/// What an order makes of a think: where to go, and where to look while no enemy is there.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ordered {
    pub goal: Option<Vec3>,
    pub look: Option<(f32, f32)>,
}

/// How far a place may be from the floor that bots can walk on.
const NEAR_FLOOR: f32 = 120.0;
/// A leader is followed from this distance on, until the bot is near again.
const FOLLOW_FROM: f32 = 170.0;
const FOLLOW_NEAR: f32 = 100.0;
/// Seconds a holding bot watches in one direction.
const WATCH_SECS: f64 = 3.5;

fn alive(players: &[Option<Player>], slot: u8) -> bool {
    let p = players.get(usize::from(slot)).and_then(Option::as_ref);
    p.is_some_and(|p| p.alive && p.joining == JoinState::Joined)
}

fn origin(eng: &EngineApi<'_>, slot: u8) -> Option<Vec3> {
    eng.ent(eng.client_edict(slot)).map(|v| v.origin)
}

/// The nearest place on the walkable floor, if the bot can get there.
fn way_to(g: &mut GameState, from: Vec3, to: Vec3) -> Option<Vec3> {
    let Some(mesh) = g.bots.nav_mesh.as_ref().filter(|m| !m.areas().is_empty()) else {
        return Some(to);
    };
    let area = mesh.area(mesh.get_nearest_nav_area(to, true)?)?;
    let floor = area.closest_point(to);
    if floor.truncate().distance(to.truncate()) > NEAR_FLOOR || (floor.z - to.z).abs() > NEAR_FLOOR
    {
        return None;
    }
    let path = cs_bot::path::find_path_simple(mesh, from, floor + Vec3::Z * 4.0)?;
    path.reached_goal.then_some(floor)
}

/// Tells the bot in `slot` what to do. `Ok(false)`: it cannot, for it is dead or no way leads
/// there. `Err` says why an order makes no sense.
pub fn give(
    g: &mut GameState,
    eng: &EngineApi<'_>,
    slot: u8,
    order: BotOrder,
) -> Result<bool, &'static str> {
    if !g.bots.is_zbot(slot) {
        return Err("this player is not a bot");
    }
    let mut userid = 0;
    if let BotOrder::Attack(other) | BotOrder::Follow(other) = order {
        if other == slot {
            return Err("a bot cannot attack or follow itself");
        }
        let team = |s: u8| Some(g.players.get(usize::from(s))?.as_ref()?.team);
        if team(other).is_none() {
            return Err("this player is not in the game");
        }
        if matches!(order, BotOrder::Attack(_)) && team(other) == team(slot) {
            return Err("a bot attacks only players of the other team");
        }
        if !alive(&g.players[..], other) {
            return Ok(false);
        }
        userid = eng.client_userid(other);
    }
    let Some(from) = origin(eng, slot).filter(|_| alive(&g.players[..], slot)) else {
        return Ok(false);
    };
    let order = match order {
        BotOrder::Go(to) | BotOrder::Hold(Some(to)) => {
            let Some(to) = way_to(g, from, to) else {
                return Ok(false);
            };
            match order {
                BotOrder::Go(_) => BotOrder::Go(to),
                _ => BotOrder::Hold(Some(to)),
            }
        }
        BotOrder::Hold(None) => BotOrder::Hold(Some(from)),
        other => other,
    };
    let taken = TakenOrder {
        order,
        userid,
        there: false,
        watch: (0.0, f64::MIN, 0),
    };
    g.bots.set_order(slot, Some(taken));
    Ok(true)
}

/// Lets the bot think for itself again; whether it had an order.
pub fn free(g: &mut GameState, slot: u8) -> Result<bool, &'static str> {
    if !g.bots.is_zbot(slot) {
        return Err("this player is not a bot");
    }
    let had = g.bots.order(slot).is_some();
    g.bots.set_order(slot, None);
    Ok(had)
}

/// What the bot is doing, in one word; `None` for a player who is not a bot.
pub fn task(g: &GameState, slot: u8) -> Option<&'static str> {
    let own = crate::bots::bot_tactical_state(g, slot)?;
    if !alive(&g.players[..], slot) {
        return Some("dead");
    }
    if let Some(taken) = g.bots.order(slot) {
        return Some(match taken.order {
            BotOrder::Go(_) if !taken.there => "go",
            BotOrder::Go(_) | BotOrder::Hold(_) => "hold",
            BotOrder::Attack(_) => "attack",
            BotOrder::Follow(_) => "follow",
        });
    }
    if let Some(doing) = crate::bots::smart_doing(g, slot) {
        return Some(doing);
    }
    Some(match own {
        BotTacticalState::Idle => "idle",
        BotTacticalState::Hunt | BotTacticalState::AssassinateVip => "hunt",
        BotTacticalState::Attack => "fight",
        BotTacticalState::Blind => "blind",
        BotTacticalState::InvestigateNoise => "search",
        BotTacticalState::MoveTo => "move",
        BotTacticalState::FetchBomb | BotTacticalState::FetchGroundWeapon => "fetch",
        BotTacticalState::PlantBomb => "plant",
        BotTacticalState::DefuseBomb => "defuse",
        BotTacticalState::GuardBomb | BotTacticalState::GuardHostages => "guard",
        BotTacticalState::Follow => "follow",
        BotTacticalState::HoldPosition => "hold",
        BotTacticalState::EscapeFromBomb => "escape",
        BotTacticalState::RescueHostage => "rescue",
        BotTacticalState::EscortVip => "escort",
        BotTacticalState::Hide => "cover",
        BotTacticalState::AmbushCamp => "ambush",
    })
}

/// Buys something for the bot as its own buy command would, and nothing else this round. Whether
/// it paid for it.
pub fn buy(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
    item: &str,
) -> Result<bool, &'static str> {
    if !g.bots.is_zbot(slot) {
        return Err("this player is not a bot");
    }
    let item = item.to_ascii_lowercase();
    if !crate::buy::buys_one_thing(&item) {
        return Err("there is nothing of this name to buy: use the names of the buy commands");
    }
    let money = |g: &GameState| g.players[usize::from(slot)].as_ref().map(|p| p.money);
    let before = money(g);
    player::client_command(g, eng, slot, &[item]);
    let paid = money(g) < before;
    if paid && let Some(state) = g.bots.buy_state_mut(usize::from(slot)) {
        state.finish();
    }
    Ok(paid)
}

/// The order of the bot for this think, if it has one that still makes sense.
pub(crate) fn think(
    players: &[Option<Player>],
    bots: &mut BotManager,
    eng: &EngineApi<'_>,
    slot: u8,
    now: f64,
) -> Option<Ordered> {
    let mut taken = bots.order(slot)?;
    let v = eng.ent(eng.client_edict(slot))?;
    let (at, eye) = (v.origin, v.origin + v.view_ofs);
    if let BotOrder::Attack(other) | BotOrder::Follow(other) = taken.order
        && (!alive(players, other) || eng.client_userid(other) != taken.userid)
    {
        bots.set_order(slot, None);
        return None;
    }
    let ordered = match taken.order {
        BotOrder::Go(to) | BotOrder::Hold(Some(to)) => {
            let near = if taken.there { 72.0 } else { 26.0 };
            taken.there =
                at.truncate().distance(to.truncate()) < near && (at.z - to.z).abs() < 80.0;
            Ordered {
                goal: (!taken.there).then_some(to),
                look: taken
                    .there
                    .then(|| watch(&mut taken, eng, eye, v.v_angle.y, now)),
            }
        }
        BotOrder::Attack(other) => Ordered {
            goal: origin(eng, other),
            look: None,
        },
        BotOrder::Follow(other) => {
            let leader = origin(eng, other)?;
            let near = if taken.there {
                FOLLOW_FROM
            } else {
                FOLLOW_NEAR
            };
            taken.there = at.distance(leader) < near;
            Ordered {
                goal: (!taken.there).then_some(leader),
                look: taken
                    .there
                    .then(|| watch(&mut taken, eng, eye, v.v_angle.y, now)),
            }
        }
        BotOrder::Hold(None) => return None,
    };
    bots.set_order(slot, Some(taken));
    Some(ordered)
}

/// Looks along one long free line after the other instead of at a wall.
fn watch(taken: &mut TakenOrder, eng: &EngineApi<'_>, eye: Vec3, yaw: f32, now: f64) -> (f32, f32) {
    // A clock that was put back counts as over, too.
    if now >= taken.watch.1 || taken.watch.1 - now > WATCH_SECS {
        let free = |yaw: f32| {
            let (s, c) = yaw.to_radians().sin_cos();
            let end = eye + Vec3::new(c, s, 0.0) * 2000.0;
            eng.trace_line(eye, end, MoveFilter::NoMonsters, None)
                .trace
                .fraction
        };
        let mut lines: Vec<(f32, f32)> = (0..16)
            .map(|i| yaw + i as f32 * 22.5)
            .map(|y| (free(y), y))
            .collect();
        lines.sort_by(|a, b| b.0.total_cmp(&a.0));
        // The longest, and the next ones that are another direction.
        let mut ways: Vec<f32> = Vec::new();
        for (free, y) in lines {
            let other = |w: &f32| cs_bot::combat::angle_diff(*w, y).abs() > 50.0;
            if ways.len() < 3 && (ways.is_empty() || free > 0.15) && ways.iter().all(other) {
                ways.push(y);
            }
        }
        let next = ways[taken.watch.2 as usize % ways.len()];
        taken.watch = (next.rem_euclid(360.0), now + WATCH_SECS, taken.watch.2 + 1);
    }
    (taken.watch.0, 0.0)
}

impl Ordered {
    /// Puts the order over what the classic brain wants. A blind bot is left alone.
    pub(crate) fn overrule(&self, decision: &mut TacticalDecision) {
        if decision.state == BotTacticalState::Blind {
            return;
        }
        decision.state = if decision.visible_enemy_count > 0 {
            BotTacticalState::Attack
        } else if self.goal.is_some() {
            BotTacticalState::MoveTo
        } else {
            BotTacticalState::HoldPosition
        };
        decision.move_goal = self.goal;
        decision.want_c4 = false;
        decision.use_key = false;
        decision.duck = decision.combat.want_crouch;
    }
}
