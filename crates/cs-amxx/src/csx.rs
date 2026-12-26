//! `csx.inc`, `csstats.inc` and `cstrike.inc` tables: what every client did in the round and on
//! the map, and the names of weapons and items.

use crate::natives::AmxxHostState;
use crate::natives_modules::csw_to_weapon_name;
use crate::players::put;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};
use cs_engine::EngineApi;

type Res = Result<i32, AmxError>;

/// Weapon numbers the statistics have room for: the game's and `custom_weapon_add`'s.
const WEAPONS: usize = 38;
const FIRST_CUSTOM: usize = 32;
const PLAYERS: usize = 33;
/// Seconds after a spawn the numbers of the round are cleared.
const CLEAR_DELAY: f64 = 0.25;

/// The first seven fields of `stats[8]` and the body hits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub kills: i32,
    pub deaths: i32,
    pub headshots: i32,
    pub teamkills: i32,
    pub shots: i32,
    pub hits: i32,
    pub damage: i32,
    /// Hits by place: anywhere, head, chest, stomach, left arm, right arm, left leg, right leg.
    pub body: [i32; 8],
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

/// What each player did on the map and in the round. Players have the numbers of clients, from 1.
#[derive(Debug)]
pub struct MapStats {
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
    pub fn damage(&mut self, attacker: usize, victim: usize, weapon: i32, damage: i32, place: i32) {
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

    pub fn death(&mut self, killer: usize, victim: usize, weapon: i32, place: i32, team: bool) {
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
    pub fn weapon(&mut self, id: usize, weapon: i32, clip: i32) -> bool {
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

    pub fn spawned(&mut self, id: usize, now: f64) {
        if let Some(p) = self.players.get_mut(id) {
            p.clear_at = Some(now + CLEAR_DELAY);
        }
    }

    pub fn frame(&mut self, now: f64) {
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

    pub fn joined(&mut self, id: usize) {
        if let Some(p) = self.players.get_mut(id) {
            *p = PlayerStats::default();
        }
    }

    /// What a player did with a weapon on the map, or since the last spawn. Weapon 0 is all.
    pub fn with_weapon(&self, id: usize, weapon: usize, round: bool) -> Counts {
        let player = self.players.get(id);
        let table = player.map(|p| if round { &p.round } else { &p.weapons });
        let counts = table.and_then(|table| table.0.get(weapon));
        counts.copied().unwrap_or_default()
    }

    /// What a player did to `victim` since its last spawn, and the weapon used last. Victim 0 is
    /// all.
    pub fn against(&self, id: usize, victim: usize) -> (Counts, usize) {
        let player = self.players.get(id).filter(|_| victim < PLAYERS);
        player.map_or_else(Default::default, |p| {
            (p.victims.0[victim], p.victim_weapon[victim])
        })
    }

    /// What `attacker` did to a player since the player's last spawn, and the weapon used last.
    /// Attacker 0 is all.
    pub fn by_attacker(&self, id: usize, attacker: usize) -> (Counts, usize) {
        let player = self.players.get(id).filter(|_| attacker < PLAYERS);
        player.map_or_else(Default::default, |p| {
            (p.attackers.0[attacker], p.attacker_weapon[attacker])
        })
    }

    fn name(&self, weapon: usize, log: bool) -> Option<&str> {
        if let Some(i) = weapon.checked_sub(FIRST_CUSTOM) {
            return self.custom.get(i).map(|c| if log { &*c.1 } else { &*c.0 });
        }
        let name = csw_to_weapon_name(weapon as i32)?.strip_prefix("weapon_")?;
        Some(if log && name == "hegrenade" {
            "grenade"
        } else {
            name
        })
    }
}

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
];

/// `get_map_objectives`: 1 bomb, 2 hostages, 4 VIP, 8 escape.
pub fn map_objectives(eng: &EngineApi<'_>) -> i32 {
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
            .any(|n| eng.find_by_classname(None, n).is_some())
    };
    kinds.iter().filter(|k| here(&k.1)).map(|k| k.0).sum()
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("get_stats2", |d, vm, p| d.get_objectives(vm, p)),
    ("get_user_stats2", |d, vm, p| d.get_user_objectives(vm, p)),
    ("get_map_objectives", |d, _, _| Ok(map_objectives(d.eng))),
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
        assert_eq!(s.by_attacker(2, 1).0.body[1], 1);
        assert_eq!(
            (s.against(1, 2), s.with_weapon(1, 28, true)),
            ((s.by_attacker(2, 1).0, 28), round[28])
        );
        assert_eq!(
            (s.with_weapon(99, 28, true), s.by_attacker(1, 99).1),
            (Counts::default(), 0)
        );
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
