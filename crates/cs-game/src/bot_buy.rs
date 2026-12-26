//! What a bot buys: `BuyState` of mp.dll (`OnEnter` `0x10011d60`, `OnUpdate` `0x10012020`).
//!
//! A bot stands for two seconds after its spawn. Then, every 0.2 s, it tries one weapon: each of
//! its profile's preferred weapons twice in turn, and when there are none left (or the
//! `bot_allow_*` cvars forbid one) a random primary weapon. As soon as it has a primary weapon, or
//! after seven tries, it buys all the rest at once and is done. It never looks at its money: the
//! buy commands do.

use cs_bot::profile::{BotDifficulty, BotWeapon, WeaponCategory};
use cs_engine::EngineApi;

use crate::GameState;
use crate::bots::to_bot_weapon;
use crate::bullets::random_float;
use crate::buy::SIGNAL_BUY;
use crate::inventory::{GRENADE_SLOT, PISTOL_SLOT, PRIMARY_WEAPON_SLOT};
use crate::player::{self, Team};
use crate::teams::JoinState;

/// Seconds a bot stands at its spawn point before it buys (`0x1001204d`).
const INITIAL_DELAY: f32 = 2.0;
/// Seconds between two tries (`0x1001210f`).
const BUY_INTERVAL: f32 = 0.2;
/// `g_flBotFullThinkInterval`: the state is updated ten times a second.
const UPDATE_INTERVAL: f32 = 0.1;
/// Tries for each preferred weapon (`0x10012137`).
const MAX_PREF_RETRIES: u8 = 2;

/// `primaryWeaponBuyInfoCT` (`0x100d3400`), with whether a weapon is a preferred one.
const PRIMARY_CT: [(BotWeapon, bool); 13] = [
    (BotWeapon::M3, false),
    (BotWeapon::Xm1014, false),
    (BotWeapon::Tmp, false),
    (BotWeapon::Mp5n, false),
    (BotWeapon::Ump45, false),
    (BotWeapon::P90, false),
    (BotWeapon::Famas, true),
    (BotWeapon::Scout, false),
    (BotWeapon::M4a1, true),
    (BotWeapon::Aug, false),
    (BotWeapon::Sg550, true),
    (BotWeapon::Awp, true),
    (BotWeapon::M249, false),
];
/// `primaryWeaponBuyInfoT` (`0x100d34c0`).
const PRIMARY_T: [(BotWeapon, bool); 13] = [
    (BotWeapon::M3, false),
    (BotWeapon::Xm1014, false),
    (BotWeapon::Mac10, false),
    (BotWeapon::Mp5n, false),
    (BotWeapon::Ump45, false),
    (BotWeapon::P90, false),
    (BotWeapon::Galil, true),
    (BotWeapon::Ak47, true),
    (BotWeapon::Scout, false),
    (BotWeapon::Sg552, true),
    (BotWeapon::Awp, true),
    (BotWeapon::G3sg1, true),
    (BotWeapon::M249, false),
];
/// `secondaryWeaponBuyInfoCT` (`0x100d349c`) and `secondaryWeaponBuyInfoT` (`0x100d355c`).
const SECONDARY_CT: [BotWeapon; 3] = [BotWeapon::P228, BotWeapon::Deagle, BotWeapon::FiveSeven];
const SECONDARY_T: [BotWeapon; 3] = [BotWeapon::P228, BotWeapon::Deagle, BotWeapon::Elite];

/// The fields of `BuyState`; a new one is a state not entered yet.
#[derive(Debug, Clone, Default)]
pub(crate) struct BuyState {
    entered: bool,
    /// `m_stateTimestamp` of the bot.
    since: f32,
    next_update: f32,
    /// `m_isInitialDelay` is over.
    started: bool,
    pref_index: usize,
    pref_retries: u8,
    retries: u8,
    done: bool,
    defuse_kit: bool,
    grenade: bool,
    shield: bool,
    pistol: bool,
}

impl BuyState {
    /// `m_doneBuying`.
    pub(crate) fn done(&self) -> bool {
        self.done
    }

    /// Somebody else has bought for the bot.
    pub(crate) fn finish(&mut self) {
        (self.entered, self.done) = (true, true);
    }
}

/// `RANDOM_FLOAT(0, 100) < percent`.
fn chance(g: &mut GameState, percent: f32) -> bool {
    random_float(g, 0.0, 100.0) < percent
}

fn has_primary(g: &GameState, slot: usize) -> bool {
    g.players[slot].as_ref().is_some_and(|p| p.has_primary)
}

fn command(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize, alias: &str) {
    if !crate::buy::internal_stopped(g, eng, slot as u8, alias) {
        player::client_command(g, eng, slot as u8, &[alias.to_string()]);
    }
}

/// `CCSBot::EquipBestWeapon` (`0x1002e430`): the primary weapon if it is allowed and has a round,
/// else the pistol, else the knife.
fn equip_best_weapon(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize) {
    let allowed = g.bots.settings.weapon_restrictions;
    let Some(p) = g.players[slot].as_ref() else {
        return;
    };
    let best = [PRIMARY_WEAPON_SLOT, PISTOL_SLOT]
        .into_iter()
        .find_map(|i| {
            let w = &p.items[i].first()?.weapon;
            let spare = usize::try_from(w.primary_ammo_type)
                .ok()
                .and_then(|t| p.ammo.get(t).copied())
                .unwrap_or(0);
            (allowed.allows_weapon(to_bot_weapon(w.id)?) && (w.clip != 0 || spare > 0))
                .then_some(w.id)
        });
    let Some(id) = best.or(Some(crate::weapons::WeaponId::Knife)) else {
        return;
    };
    crate::weapons::core::select_item(g, eng, slot as u8, id);
}

/// `BuyState::OnEnter`.
fn enter(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize, now: f32) -> Option<BuyState> {
    equip_best_weapon(g, eng, slot);
    let allowed = g.bots.settings.weapon_restrictions;
    let p = g.players[slot].as_ref()?;
    let (team, money, has_primary) = (p.team, p.money, p.has_primary);
    let pistol = p.items[PISTOL_SLOT].first().map(|i| i.weapon.id);
    let mut state = BuyState {
        entered: true,
        since: now,
        ..BuyState::default()
    };
    if team == Team::Ct {
        if g.rules.map_has_bomb_target() {
            state.defuse_kit = chance(g, 50.0);
        }
        if !has_primary && allowed.allow_shield && money > 2500 {
            state.shield = chance(g, if money < 4000 { 33.3 } else { 10.0 });
        }
    }
    if allowed.allow_grenades {
        state.grenade = chance(g, 33.3);
    }
    if allowed.allow_pistols {
        state.pistol = match pistol.and_then(to_bot_weapon) {
            None => true,
            // The pistol of the team: the bot may want another one.
            Some(w)
                if (team == Team::Terrorist && w == BotWeapon::Glock18)
                    || (team == Team::Ct && w == BotWeapon::Usp) =>
            {
                let others = allowed.allow_shotguns
                    || allowed.allow_sub_machine_guns
                    || allowed.allow_rifles
                    || allowed.allow_machine_guns
                    || allowed.allow_shield
                    || allowed.allow_snipers;
                chance(g, if !others || money < 1000 { 75.0 } else { 33.3 })
            }
            Some(_) => false,
        };
    }
    Some(state)
}

/// `BuyState::OnUpdate` of the bot in `slot`.
pub(crate) fn update(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize) {
    let Some(mut state) = g.bots.buy_state(slot).cloned() else {
        return;
    };
    let Some(p) = g.players[slot].as_ref() else {
        return;
    };
    if !p.alive || p.joining != JoinState::Joined || state.done {
        return;
    }
    let in_buy_zone = p.signals.state() & SIGNAL_BUY != 0;
    let now = eng.time() as f32;
    if !state.entered {
        let Some(entered) = enter(g, eng, slot, now) else {
            return;
        };
        state = entered;
    }
    if now >= state.next_update {
        state.next_update = now + UPDATE_INTERVAL;
        if !state.started && now - state.since >= INITIAL_DELAY {
            state.started = true;
        }
        if state.started {
            if !in_buy_zone {
                // "%s bot spawned outside of a buy zone"
                state.done = true;
            } else if now - state.since > BUY_INTERVAL {
                state.since = now;
                buy(g, eng, slot, &mut state);
            }
        }
    }
    if let Some(kept) = g.bots.buy_state_mut(slot) {
        *kept = state;
    }
}

/// One try.
fn buy(g: &mut GameState, eng: &mut EngineApi<'_>, slot: usize, state: &mut BuyState) {
    let allowed = g.bots.settings.weapon_restrictions;
    let Some(prefs) = g.bots.weapon_preferences(slot).map(<[_]>::to_vec) else {
        return;
    };
    if let Some(&wanted) = prefs.get(state.pref_index) {
        if state.pref_retries >= MAX_PREF_RETRIES {
            state.pref_index += 1;
            state.pref_retries = 0;
            return;
        }
        let Some(p) = g.players[slot].as_ref() else {
            return;
        };
        // It has one from the last round.
        if p.active_item.and_then(to_bot_weapon) == Some(wanted)
            || (p.owns_shield && wanted == BotWeapon::ShieldGun)
        {
            state.pref_index = usize::MAX;
            return;
        }
        state.pref_retries += 1;
        // The pistols a team starts with are in none of the tables, so nothing forbids them.
        if matches!(wanted, BotWeapon::Glock18 | BotWeapon::Usp) || allowed.allows_weapon(wanted) {
            command(g, eng, slot, wanted.buy_alias());
            return;
        }
    }

    let Some(team) = g.players[slot].as_ref().map(|p| p.team) else {
        return;
    };
    if !has_primary(g, slot) {
        if state.shield {
            g.shield_refused = false;
            command(g, eng, slot, "shield");
            state.shield = !g.shield_refused;
        } else {
            buy_random_primary(g, eng, slot, team, state.retries);
        }
        if !has_primary(g, slot) {
            state.retries += 1;
            if state.retries <= 6 {
                return;
            }
        }
    }

    if has_primary(g, slot) {
        command(g, eng, slot, "primammo");
    }
    // Armour last, so that there is money for a weapon.
    command(g, eng, slot, "vesthelm");
    command(g, eng, slot, "vest");
    let likes_a_pistol = prefs.iter().any(|w| w.category() == WeaponCategory::Pistol);
    if allowed.allow_pistols && !likes_a_pistol {
        if state.pistol {
            let which = g.random_range(0, 2) as usize;
            let table = if team == Team::Terrorist {
                SECONDARY_T
            } else {
                SECONDARY_CT
            };
            command(g, eng, slot, table[which].buy_alias());
            state.pistol = false;
        }
        command(g, eng, slot, "secammo");
    }
    let has_grenade = g.players[slot]
        .as_ref()
        .is_some_and(|p| !p.items[GRENADE_SLOT].is_empty());
    if state.grenade && !has_grenade {
        // Flash grenades only in a team of bots, not to blind friendly humans.
        let bots_only = g.players.iter().enumerate().all(|(i, p)| {
            p.as_ref()
                .is_none_or(|p| p.team != team || eng.is_fake_client(i as u8))
        });
        let r = random_float(g, 0.0, 100.0);
        let alias = if r < 10.0 {
            "sgren"
        } else if bots_only && r < 35.0 {
            "flash"
        } else {
            "hegren"
        };
        command(g, eng, slot, alias);
    }
    if state.defuse_kit {
        command(g, eng, slot, "defuser");
    }
    state.done = true;
}

/// A random weapon of the team's table (`0x1001235b`).
fn buy_random_primary(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: usize,
    team: Team,
    retries: u8,
) {
    let allowed = g.bots.settings.weapon_restrictions;
    // Sniper rifles are chosen less often.
    let want_sniper = chance(g, 50.0);
    let table = if team == Team::Terrorist {
        PRIMARY_T
    } else {
        PRIMARY_CT
    };
    let mut stock: Vec<(BotWeapon, bool)> = table
        .into_iter()
        .filter(|(w, _)| {
            allowed.allows_weapon(*w) && (want_sniper || w.category() != WeaponCategory::Sniper)
        })
        .collect();
    // Hard and expert bots take a preferred one at the first try.
    if retries == 0
        && g.bots.settings.bot_difficulty >= BotDifficulty::Hard
        && stock.iter().any(|(_, preferred)| *preferred)
    {
        stock.retain(|(_, preferred)| *preferred);
    }
    if stock.is_empty() {
        return;
    }
    let which = g.random_range(0, stock.len() as i32 - 1) as usize;
    command(g, eng, slot, stock[which].0.buy_alias());
}
