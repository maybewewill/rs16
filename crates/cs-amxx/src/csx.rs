//! `csx.inc`, `csstats.inc` and `cstrike.inc` tables: what every client did in the round and on
//! the map, and the names of weapons and items.

use crate::natives::AmxxHostState;
use crate::players::put;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// Weapon numbers the statistics have room for: the game's and `custom_weapon_add`'s.
const WEAPONS: usize = 38;
const FIRST_CUSTOM: usize = 32;
const PLAYERS: usize = 33;
/// Seconds after a spawn the numbers of the round are cleared.
const CLEAR_DELAY: f64 = 0.25;

/// The first seven fields of `stats[8]` and the body hits.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Counts {
    kills: i32,
    deaths: i32,
    headshots: i32,
    teamkills: i32,
    shots: i32,
    hits: i32,
    damage: i32,
    body: [i32; 8],
}

impl Counts {
    fn hit(&mut self, damage: i32, place: usize) {
        self.hits += 1;
        self.damage += damage;
        if let Some(b) = self.body.get_mut(place) {
            *b += 1;
        }
    }

    fn kill(&mut self, headshot: bool, team: bool) {
        self.kills += 1;
        self.headshots += i32::from(headshot);
        self.teamkills += i32::from(team);
    }

    fn write(&self, vm: &mut PawnVm, stats: i32, body: i32) -> Result<(), AmxError> {
        let all = [
            self.kills,
            self.deaths,
            self.headshots,
            self.teamkills,
            self.shots,
            self.hits,
            self.damage,
        ];
        for (i, v) in all.into_iter().enumerate() {
            vm.write_cell(stats + i as i32 * 4, v)?;
        }
        for (i, &v) in self.body.iter().enumerate() {
            vm.write_cell(body + i as i32 * 4, v)?;
        }
        Ok(())
    }
}

/// Counts for a list of others; entry 0 is the sum of them.
#[derive(Debug, Clone)]
struct Table<const N: usize>([Counts; N]);

impl<const N: usize> Default for Table<N> {
    fn default() -> Self {
        Self([Counts::default(); N])
    }
}

impl<const N: usize> Table<N> {
    fn add(&mut self, i: usize, change: impl Fn(&mut Counts)) {
        change(&mut self.0[0]);
        if let Some(c) = self.0.get_mut(i).filter(|_| i > 0) {
            change(c);
        }
    }
}

#[derive(Debug, Clone)]
struct PlayerStats {
    weapons: Table<WEAPONS>,
    /// Since the last spawn.
    round: Table<WEAPONS>,
    victims: Table<PLAYERS>,
    attackers: Table<PLAYERS>,
    /// The weapon used last against each victim and by each attacker.
    victim_weapon: [usize; PLAYERS],
    attacker_weapon: [usize; PLAYERS],
    /// The weapon in the hands and its clip, to see shots.
    clip: (i32, i32),
    /// The numbers of the round go at this time: a moment after the spawn, when the plugins have
    /// shown them.
    clear_at: Option<f64>,
}

impl Default for PlayerStats {
    fn default() -> Self {
        Self {
            weapons: Table::default(),
            round: Table::default(),
            victims: Table::default(),
            attackers: Table::default(),
            victim_weapon: [0; PLAYERS],
            attacker_weapon: [0; PLAYERS],
            clip: (0, 0),
            clear_at: None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct MapStats {
    players: Vec<PlayerStats>,
    /// `custom_weapon_add`: name, name in the log, melee.
    custom: Vec<(String, String, bool)>,
}

impl Default for MapStats {
    fn default() -> Self {
        Self {
            players: vec![PlayerStats::default(); PLAYERS],
            custom: Vec::new(),
        }
    }
}

impl MapStats {
    fn both(&mut self, id: usize, weapon: usize, change: impl Fn(&mut Counts)) {
        self.players[id].weapons.add(weapon, &change);
        self.players[id].round.add(weapon, &change);
    }

    /// `attacker`, `victim`: client numbers.
    pub(crate) fn damage(
        &mut self,
        attacker: usize,
        victim: usize,
        weapon: i32,
        damage: i32,
        place: i32,
    ) {
        if attacker == 0 || attacker >= PLAYERS || victim == 0 || victim >= PLAYERS {
            return;
        }
        let weapon = usize::try_from(weapon).unwrap_or(0);
        let place = usize::try_from(place).unwrap_or(0);
        self.both(attacker, weapon, |c| c.hit(damage, place));
        self.players[attacker]
            .victims
            .add(victim, |c| c.hit(damage, place));
        self.players[victim]
            .attackers
            .add(attacker, |c| c.hit(damage, place));
        self.players[attacker].victim_weapon[victim] = weapon;
        self.players[victim].attacker_weapon[attacker] = weapon;
    }

    pub(crate) fn death(
        &mut self,
        killer: usize,
        victim: usize,
        weapon: i32,
        place: i32,
        team: bool,
    ) {
        if victim == 0 || victim >= PLAYERS {
            return;
        }
        let weapon = usize::try_from(weapon).unwrap_or(0);
        self.both(victim, weapon, |c| c.deaths += 1);
        if killer == 0 || killer >= PLAYERS || killer == victim {
            return;
        }
        let head = place == 1;
        self.both(killer, weapon, |c| c.kill(head, team));
        self.players[killer]
            .victims
            .add(victim, |c| c.kill(head, team));
        self.players[victim]
            .attackers
            .add(killer, |c| c.kill(head, team));
    }

    /// `CurWeapon`: a smaller clip in the same weapon is a shot (`true`).
    pub(crate) fn weapon(&mut self, id: usize, weapon: i32, clip: i32) -> bool {
        let Some(p) = self.players.get_mut(id) else {
            return false;
        };
        let before = std::mem::replace(&mut p.clip, (weapon, clip));
        let shot = before.0 == weapon && clip < before.1;
        if shot {
            self.shot(id, usize::try_from(weapon).unwrap_or(0));
        }
        shot
    }

    fn shot(&mut self, id: usize, weapon: usize) {
        self.both(id, weapon, |c| c.shots += 1);
    }

    pub(crate) fn spawned(&mut self, id: usize, now: f64) {
        if let Some(p) = self.players.get_mut(id) {
            p.clear_at = Some(now + CLEAR_DELAY);
        }
    }

    pub(crate) fn frame(&mut self, now: f64) {
        for p in &mut self.players {
            if p.clear_at.is_some_and(|t| t <= now) {
                *p = PlayerStats {
                    weapons: std::mem::take(&mut p.weapons),
                    clip: p.clip,
                    ..PlayerStats::default()
                };
            }
        }
    }

    pub(crate) fn joined(&mut self, id: usize) {
        if let Some(p) = self.players.get_mut(id) {
            *p = PlayerStats::default();
        }
    }

    fn name(&self, weapon: usize, log: bool) -> Option<&str> {
        if let Some(i) = weapon.checked_sub(FIRST_CUSTOM) {
            return self.custom.get(i).map(|c| if log { &*c.1 } else { &*c.0 });
        }
        let name = ITEMS.iter().find(|i| i.0 == weapon as i32 && i.0 <= 30)?.1;
        Some(if log && name == "hegrenade" {
            "grenade"
        } else {
            name
        })
    }
}

/// `CSI_*`: number, name, other name of the buy commands, `CS_WEAPONCLASS_*`.
#[rustfmt::skip]
const ITEMS: &[(i32, &str, &str, i32)] = &[
    (1, "p228", "228compact", 2), (3, "scout", "", 8), (4, "hegrenade", "hegren", 3),
    (5, "xm1014", "autoshotgun", 5), (6, "c4", "", 0), (7, "mac10", "", 4),
    (8, "aug", "bullpup", 7), (9, "smokegrenade", "sgren", 3), (10, "elite", "elites", 2),
    (11, "fiveseven", "fn57", 2), (12, "ump45", "sm", 4), (13, "sg550", "krieg550", 8),
    (14, "galil", "defender", 7), (15, "famas", "clarion", 7), (16, "usp", "km45", 2),
    (17, "glock18", "glock", 2), (18, "awp", "magnum", 8), (19, "mp5navy", "mp5", 4),
    (20, "m249", "", 6), (21, "m3", "12gauge", 5), (22, "m4a1", "", 7), (23, "tmp", "mp", 4),
    (24, "g3sg1", "d3au1", 8), (25, "flashbang", "flash", 3), (26, "deagle", "nighthawk", 2),
    (27, "sg552", "krieg552", 7), (28, "ak47", "cv47", 7), (29, "knife", "", 1),
    (30, "p90", "c90", 4), (31, "vest", "kevlar", 0), (32, "vesthelm", "assaultsuit", 0),
    (33, "defuser", "thighpack", 0), (34, "nvgs", "", 0), (35, "shield", "shieldgun", 0),
    (36, "primammo", "buyammo1", 0), (37, "secammo", "buyammo2", 0),
];

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

fn client(vm: &PawnVm, p: i32, index: usize) -> Result<usize, AmxError> {
    let id = vm.param(p, index)?;
    match usize::try_from(id)
        .ok()
        .filter(|i| (1..PLAYERS).contains(i))
    {
        Some(i) => Ok(i),
        None => fail(format!("Invalid player id {id}")),
    }
}

/// Any number below `xmod_get_maxweapons`: plugins count up to it.
fn weapon(vm: &PawnVm, p: i32, index: usize) -> Result<usize, AmxError> {
    let id = vm.param(p, index)?;
    let weapon = usize::try_from(id).ok().filter(|&w| w < WEAPONS);
    weapon.map_or_else(|| fail(format!("Invalid weapon id {id}")), Ok)
}

fn custom(s: &AmxxHostState, vm: &PawnVm, p: i32) -> Result<usize, AmxError> {
    match weapon(vm, p, 1)? {
        w if w >= FIRST_CUSTOM && w - FIRST_CUSTOM < s.map_stats.custom.len() => Ok(w),
        w => fail(format!("Invalid custom weapon id {w}")),
    }
}

/// `get_user_wstats` and `get_user_wrstats`.
fn of_weapon(s: &AmxxHostState, vm: &mut PawnVm, p: i32, round: bool) -> Res {
    let stats = &s.map_stats.players[client(vm, p, 1)?];
    let table = if round { &stats.round } else { &stats.weapons };
    let counts = table.0[weapon(vm, p, 2)?];
    if counts.shots == 0 && counts.hits == 0 && counts.kills == 0 && counts.deaths == 0 {
        return Ok(0);
    }
    counts.write(vm, vm.param(p, 3)?, vm.param(p, 4)?)?;
    Ok(1)
}

/// `get_user_vstats` and `get_user_astats`.
fn of_other(s: &AmxxHostState, vm: &mut PawnVm, p: i32, attackers: bool) -> Res {
    let stats = &s.map_stats.players[client(vm, p, 1)?];
    let other = vm.param(p, 2)?;
    if !(0..PLAYERS as i32).contains(&other) {
        return fail(format!("Invalid player id {other}"));
    }
    let other = other as usize;
    let (table, weapons) = if attackers {
        (&stats.attackers, &stats.attacker_weapon)
    } else {
        (&stats.victims, &stats.victim_weapon)
    };
    let counts = table.0[other];
    if counts.hits == 0 && counts.kills == 0 {
        return Ok(0);
    }
    counts.write(vm, vm.param(p, 3)?, vm.param(p, 4)?)?;
    if vm.param_or(p, 6, 0)? > 0 {
        let name = s.map_stats.name(weapons[other], false).unwrap_or("");
        put(vm, p, 5, name.as_bytes())?;
    }
    Ok(1)
}

fn weapon_name(s: &AmxxHostState, vm: &mut PawnVm, p: i32, log: bool) -> Res {
    let name = s.map_stats.name(weapon(vm, p, 1)?, log).unwrap_or("");
    put(vm, p, 2, name.as_bytes())
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("get_user_wstats", |s, vm, p| of_weapon(s, vm, p, false)),
    ("get_user_wrstats", |s, vm, p| of_weapon(s, vm, p, true)),
    ("get_user_rstats", |s, vm, p| {
        let counts = s.map_stats.players[client(vm, p, 1)?].round.0[0];
        counts.write(vm, vm.param(p, 2)?, vm.param(p, 3)?)?;
        Ok(1)
    }),
    ("get_user_vstats", |s, vm, p| of_other(s, vm, p, false)),
    ("get_user_astats", |s, vm, p| of_other(s, vm, p, true)),
    ("reset_user_wstats", |s, vm, p| {
        let id = client(vm, p, 1)?;
        s.map_stats.joined(id);
        Ok(1)
    }),
    ("custom_weapon_add", |s, vm, p| {
        let custom = &mut s.map_stats.custom;
        if custom.len() == WEAPONS - FIRST_CUSTOM {
            return Ok(0);
        }
        let name = vm.param_string(p, 1)?;
        let log = if vm.param_count(p)? >= 3 {
            vm.param_string(p, 3)?
        } else {
            String::new()
        };
        let log = if log.is_empty() { name.clone() } else { log };
        custom.push((name, log, vm.param_or(p, 2, 0)? != 0));
        Ok((FIRST_CUSTOM + custom.len() - 1) as i32)
    }),
    ("custom_weapon_shot", |s, vm, p| {
        let (weapon, id) = (custom(s, vm, p)?, client(vm, p, 2)?);
        s.map_stats.shot(id, weapon);
        Ok(1)
    }),
    ("xmod_is_melee_wpn", |s, vm, p| {
        let melee = match weapon(vm, p, 1)?.checked_sub(FIRST_CUSTOM) {
            Some(i) => s.map_stats.custom.get(i).is_some_and(|c| c.2),
            None => vm.param(p, 1)? == 29,
        };
        Ok(i32::from(melee))
    }),
    ("xmod_get_wpnname", |s, vm, p| weapon_name(s, vm, p, false)),
    ("xmod_get_wpnlogname", |s, vm, p| {
        weapon_name(s, vm, p, true)
    }),
    ("xmod_get_maxweapons", |_, _, _| Ok(WEAPONS as i32)),
    ("xmod_get_stats_size", |_, _, _| Ok(8)),
    ("cs_get_item_id", |_, vm, p| {
        let name = vm.param_string(p, 1)?;
        let short = name
            .strip_prefix("weapon_")
            .or_else(|| name.strip_prefix("item_"));
        let short = short.unwrap_or(&name);
        let item = ITEMS
            .iter()
            .find(|i| i.1 == short || !i.2.is_empty() && i.2 == short);
        if vm.param_count(p)? >= 2 {
            vm.write_cell(vm.param(p, 2)?, item.map_or(0, |i| i.3))?;
        }
        Ok(item.map_or(0, |i| i.0))
    }),
    ("cs_get_item_alias", |_, vm, p| {
        let id = vm.param(p, 1)?;
        let Some(item) = ITEMS.iter().find(|i| i.0 == id) else {
            return Ok(0);
        };
        put(vm, p, 2, item.1.as_bytes())?;
        if vm.param_or(p, 5, 0)? > 0 {
            put(vm, p, 4, item.2.as_bytes())?;
        }
        Ok(1)
    }),
];

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("get_map_objectives", |d, _, _| {
        let kinds: [(i32, &[&str]); 4] = [
            (1, &["func_bomb_target", "info_bomb_target"]),
            (
                2,
                &[
                    "func_hostage_rescue",
                    "info_hostage_rescue",
                    "hostage_entity",
                    "monster_scientist",
                ],
            ),
            (4, &["func_vip_safetyzone", "info_vip_start"]),
            (8, &["func_escapezone"]),
        ];
        let here = |names: &&[&str]| {
            names
                .iter()
                .any(|n| d.eng.find_by_classname(None, n).is_some())
        };
        Ok(kinds.iter().filter(|k| here(&k.1)).map(|k| k.0).sum())
    }),
    ("custom_weapon_dmg", |d, vm, p| {
        let weapon = custom(d.state, vm, p)? as i32;
        let (attacker, victim) = (client(vm, p, 2)?, client(vm, p, 3)?);
        let (damage, place) = (vm.param(p, 4)?, vm.param_or(p, 5, 0)?);
        if damage < 1 {
            return fail(format!("Invalid damage {damage}"));
        }
        if !(0..8).contains(&place) {
            return fail(format!("Invalid aiming {place}"));
        }
        let team = |id: usize| d.hooks.get_user_team(id as u8 - 1);
        let same = team(attacker) == team(victim);
        d.state
            .map_stats
            .damage(attacker, victim, weapon, damage, place);
        let args = [
            attacker as i32,
            victim as i32,
            damage,
            weapon,
            place,
            i32::from(same),
        ];
        for i in 0..d.peers.len() {
            d.call_with_cells(vm, i, "client_damage", &args);
        }
        Ok(1)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_is_counted_and_forgotten() {
        let mut s = MapStats::default();
        s.weapon(1, 28, 30);
        s.weapon(1, 28, 29);
        s.weapon(1, 16, 12);
        s.damage(1, 2, 28, 110, 1);
        s.death(1, 2, 28, 1, false);
        let round = s.players[1].round.0;
        assert_eq!((round[0].shots, round[28].shots), (1, 1));
        assert_eq!(
            (round[28].kills, round[28].headshots, round[28].damage),
            (1, 1, 110)
        );
        assert_eq!(s.players[2].attackers.0[1].body[1], 1);
        assert_eq!(s.name(s.players[2].attacker_weapon[1], false), Some("ak47"));
        s.spawned(1, 5.0);
        s.frame(5.2);
        assert_eq!(s.players[1].round.0[0].kills, 1);
        s.frame(5.3);
        assert_eq!(s.players[1].round.0[0].kills, 0);
        assert_eq!(s.players[1].weapons.0[28].kills, 1);
        s.death(0, 1, 0, 0, false);
        assert_eq!(s.players[1].round.0[0].deaths, 1);
    }
}
