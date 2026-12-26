//! What to buy: the team saves together and buys together.

use super::skill::{Dice, Skill};
use crate::buy::{BuyItem, WeaponRestrictions, can_team_buy_weapon, weapon_cost};
use crate::profile::{BotTeam, BotWeapon as W, WeaponCategory};

const VEST: i32 = 650;
const SUIT: i32 = 1000;
const HELMET: i32 = 350;
const KIT: i32 = 200;

/// What the team does with its money this round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Budget {
    /// Pistols only: the next round is worth more.
    Save,
    /// Everything there is: there is no next round, or it would not get better.
    Force,
    #[default]
    Full,
}

/// The budget of a team whose players have `money` each.
pub fn budget(side: BotTeam, money: &[i32], last_round: bool, skill: &Skill) -> Budget {
    if money.is_empty() || last_round {
        return Budget::Force;
    }
    // A rifle with armour, or at least a small one.
    let full = if side == BotTeam::Terrorist {
        3500
    } else {
        4100
    };
    let rich = money.iter().filter(|m| **m >= full).count();
    let share = rich as f32 / money.len() as f32;
    if share >= 0.55 {
        return Budget::Full;
    }
    let mean = money.iter().sum::<i32>() / money.len() as i32;
    // Even a lost round brings 1400 and more: who has enough next time waits.
    let patient = skill.tactics > 0.3 && mean < 2300;
    if patient { Budget::Save } else { Budget::Force }
}

/// Everything about a player that matters in the shop.
#[derive(Debug, Clone)]
pub struct Purse<'a> {
    pub side: BotTeam,
    pub money: i32,
    pub primary: Option<W>,
    pub secondary: Option<W>,
    pub armor: f32,
    pub helmet: bool,
    pub kit: bool,
    pub grenades: [u8; 3],
    pub bomb_map: bool,
    pub vip_map: bool,
    /// Plays the sniper of the team.
    pub sniper: bool,
    /// How many of the team have a kit already.
    pub kits: usize,
    pub first_round: bool,
    pub allowed: &'a WeaponRestrictions,
}

/// The things to buy, in this order.
pub fn shop(p: &Purse<'_>, budget: Budget, skill: &Skill, dice: &mut Dice) -> Vec<BuyItem> {
    let mut left = p.money;
    let mut list = Vec::new();
    let mut buy = |item: BuyItem, cost: i32, left: &mut i32| {
        let can = *left >= cost;
        if can {
            *left -= cost;
            list.push(item);
        }
        can
    };
    let ok = |w: W| p.allowed.allows_weapon(w) && can_team_buy_weapon(p.side, w, p.vip_map);
    let terrorist = p.side == BotTeam::Terrorist;
    let wants_kit = !terrorist && p.bomb_map && !p.kit;

    if p.first_round && p.primary.is_none() {
        // 800: armour, a kit, or flashes for the others.
        match dice.pick(&[3.0, if wants_kit { 1.5 } else { 0.0 }, skill.grenades]) {
            Some(1) => {
                buy(BuyItem::Defuser, KIT, &mut left);
                buy(BuyItem::Weapon(W::Flashbang), 200, &mut left);
            }
            Some(2) => {
                buy(BuyItem::Weapon(W::Flashbang), 200, &mut left);
                buy(BuyItem::Weapon(W::SmokeGrenade), 300, &mut left);
            }
            _ if p.armor < 60.0 => {
                buy(BuyItem::Vest, VEST, &mut left);
            }
            _ => {}
        }
        buy(BuyItem::SecondaryAmmo, 0, &mut left);
        return list;
    }

    let mut armed = p.primary.is_some();
    if budget != Budget::Save && !armed {
        let suit = if p.armor > 60.0 { 0 } else { VEST };
        let best: &[W] = match (p.sniper && left >= 5200, terrorist) {
            (true, _) => &[W::Awp],
            (false, true) => &[W::Ak47, W::Galil],
            (false, false) => &[W::M4a1, W::Famas],
        };
        let small: &[W] = match terrorist {
            true => &[W::Galil, W::Mp5n, W::Ump45, W::Mac10, W::M3],
            false => &[W::Famas, W::Mp5n, W::Ump45, W::Tmp, W::M3],
        };
        // First what goes together with armour, then the weapon alone, then whatever is allowed.
        let rest = [
            W::Ak47,
            W::M4a1,
            W::Sg552,
            W::Aug,
            W::Galil,
            W::Famas,
            W::Awp,
            W::G3sg1,
            W::Sg550,
            W::Scout,
            W::P90,
            W::M249,
            W::Mp5n,
            W::Ump45,
            W::Xm1014,
            W::M3,
            W::Mac10,
            W::Tmp,
        ];
        let with = |w: &&W| ok(**w) && left >= weapon_cost(**w) + suit;
        let alone = |w: &&W| ok(**w) && left >= weapon_cost(**w);
        let pick = best
            .iter()
            .find(with)
            .or_else(|| small.iter().find(with))
            .or_else(|| rest.iter().find(with))
            .or_else(|| rest.iter().find(alone));
        if let Some(w) = pick {
            armed = buy(BuyItem::Weapon(*w), weapon_cost(*w), &mut left);
        }
    }
    if budget != Budget::Save {
        if p.armor < 60.0 {
            if !(left >= SUIT && buy(BuyItem::VestHelm, SUIT, &mut left)) {
                buy(BuyItem::Vest, VEST, &mut left);
            }
        } else if !p.helmet {
            buy(BuyItem::Helmet, HELMET, &mut left);
        }
    }
    let small_gun = p.secondary.is_none_or(|w| matches!(w, W::Glock18 | W::Usp));
    // A saving team still likes a heavy pistol if the next round stays a full one.
    let spare = if budget == Budget::Save {
        left - 1900
    } else {
        left
    };
    let deagle = weapon_cost(W::Deagle);
    if small_gun && ok(W::Deagle) && (!armed || left > 1500) && spare >= deagle {
        buy(BuyItem::Weapon(W::Deagle), deagle, &mut left);
    }
    if wants_kit && (p.kits < 2 || left > 900) && (budget != Budget::Save || left > 2200) {
        buy(BuyItem::Defuser, KIT, &mut left);
    }
    if budget != Budget::Save && p.allowed.allow_grenades {
        let [he, flash, smoke] = p.grenades;
        let use_them = skill.grenades;
        if he == 0 && dice.chance(0.3 + 0.7 * use_them) {
            buy(BuyItem::Weapon(W::HeGrenade), 300, &mut left);
        }
        for _ in flash..2 {
            if dice.chance(0.2 + 0.7 * use_them) {
                buy(BuyItem::Weapon(W::Flashbang), 200, &mut left);
            }
        }
        if smoke == 0 && dice.chance(0.15 + 0.75 * use_them) {
            buy(BuyItem::Weapon(W::SmokeGrenade), 300, &mut left);
        }
    }
    if armed {
        list.push(BuyItem::PrimaryAmmo);
    }
    list.push(BuyItem::SecondaryAmmo);
    list
}

/// How much a weapon on the floor is worth picking up.
pub fn worth(w: W) -> i32 {
    match w {
        W::Awp => 95,
        W::Ak47 | W::M4a1 => 100,
        W::Aug | W::Sg552 => 97,
        W::Galil | W::Famas => 80,
        W::Sg550 | W::G3sg1 | W::Scout => 70,
        W::M249 | W::P90 => 72,
        _ if w.category() == WeaponCategory::Smg => 55,
        _ if w.category() == WeaponCategory::Shotgun => 45,
        W::Deagle => 20,
        _ if w.is_pistol() => 10,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn purse(side: BotTeam, money: i32, allowed: &WeaponRestrictions) -> Purse<'_> {
        Purse {
            side,
            money,
            primary: None,
            secondary: Some(W::Usp),
            armor: 0.0,
            helmet: false,
            kit: false,
            grenades: [0; 3],
            bomb_map: true,
            vip_map: false,
            sniper: false,
            kits: 0,
            first_round: false,
            allowed,
        }
    }

    #[test]
    fn a_team_saves_and_buys_together() {
        let skill = Skill::level(4);
        let t = BotTeam::Terrorist;
        assert_eq!(
            budget(t, &[1900, 1500, 2100, 1400, 2000], false, &skill),
            Budget::Save
        );
        assert_eq!(
            budget(t, &[1900, 1500, 2100, 1400, 2000], true, &skill),
            Budget::Force
        );
        assert_eq!(
            budget(t, &[5000, 4000, 4100, 1400, 6000], false, &skill),
            Budget::Full
        );
    }

    #[test]
    fn nobody_spends_more_than_there_is_and_saving_means_saving() {
        let allowed = WeaponRestrictions::default();
        let skill = Skill::level(4);
        for seed in 0..60 {
            for money in [0, 800, 1500, 2400, 3300, 4600, 8000, 16000] {
                for side in [BotTeam::Terrorist, BotTeam::CounterTerrorist] {
                    let p = purse(side, money, &allowed);
                    for b in [Budget::Save, Budget::Force, Budget::Full] {
                        let list = shop(&p, b, &skill, &mut Dice(seed));
                        let cost: i32 = list.iter().map(|i| i.fixed_cost()).sum();
                        assert!(cost <= money, "{list:?} for {money}");
                        if b == Budget::Save {
                            let gun =
                                |i: &BuyItem| matches!(i, BuyItem::Weapon(w) if w.is_primary());
                            assert!(!list.iter().any(gun));
                            assert!(money - cost >= money.min(1900));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_forbidden_is_not_bought() {
        let mut allowed = WeaponRestrictions::default();
        allowed.pistols_only();
        let p = purse(BotTeam::CounterTerrorist, 16000, &allowed);
        for seed in 0..30 {
            let list = shop(&p, Budget::Full, &Skill::level(4), &mut Dice(seed));
            let bad = |i: &BuyItem| matches!(i, BuyItem::Weapon(w) if !w.is_pistol());
            assert!(!list.iter().any(bad), "{list:?}");
        }
    }
}
