//! Natives about clients in the game: who they are, what they hold and look at, their commands.

use cs_engine::consts::{FL_FAKECLIENT, FL_PROXY};
use cs_engine::{EdictId, EngineApi, ForceUnmodified};
use glam::Vec3;

use crate::natives::{AmxxNativeDispatch, PLUGIN_HANDLED, PLUGIN_HANDLED_MAIN, read_amx_vec3};
use crate::natives_modules::parse_amxx_flags;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const MAX_WEAPONS: i32 = 32;

/// Flags of `get_players`.
mod list {
    pub const NO_DEAD: i32 = 1;
    pub const NO_ALIVE: i32 = 1 << 1;
    pub const NO_BOTS: i32 = 1 << 2;
    pub const NO_HUMANS: i32 = 1 << 3;
    pub const TEAM: i32 = 1 << 4;
    pub const NAME_PART: i32 = 1 << 5;
    pub const ANY_CASE: i32 = 1 << 6;
    pub const NO_HLTV: i32 = 1 << 7;
    pub const CONNECTING: i32 = 1 << 8;
}

/// Flags of `find_player`.
mod find {
    pub const NAME: i32 = 1;
    pub const NAME_PART: i32 = 1 << 1;
    pub const AUTHID: i32 = 1 << 2;
    pub const IP: i32 = 1 << 3;
    pub const TEAM: i32 = 1 << 4;
    pub const TEXT: i32 = NAME | NAME_PART | AUTHID | IP | TEAM;
    pub const NO_DEAD: i32 = 1 << 5;
    pub const NO_ALIVE: i32 = 1 << 6;
    pub const NO_BOTS: i32 = 1 << 7;
    pub const NO_HUMANS: i32 = 1 << 8;
    pub const LAST: i32 = 1 << 9;
    pub const USERID: i32 = 1 << 10;
    pub const ANY_CASE: i32 = 1 << 11;
    pub const CONNECTING: i32 = 1 << 12;
}

struct Seen {
    alive: bool,
    bot: bool,
    hltv: bool,
}

fn same(a: &str, b: &str, any_case: bool) -> bool {
    if any_case {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn holds(text: &str, part: &str, any_case: bool) -> bool {
    match any_case {
        true => text
            .to_ascii_lowercase()
            .contains(&part.to_ascii_lowercase()),
        false => text.contains(part),
    }
}

/// A registered command is a word, or a word and its first argument (`say /menu`).
fn command_matches(registered: &str, command: &str, arg: &str) -> bool {
    match registered.split_once(' ') {
        Some((word, rest)) if !rest.is_empty() => {
            word.eq_ignore_ascii_case(command) && rest.eq_ignore_ascii_case(arg)
        }
        _ => registered.trim_end().eq_ignore_ascii_case(command),
    }
}

/// What a client looks at, as `get_user_aiming` finds it: what was hit, the place on a body,
/// and how far (0 when nothing was).
pub fn aim(eng: &EngineApi<'_>, slot: u8, range: f32) -> Option<(Option<EdictId>, i32, f32)> {
    let own = eng.client_edict(slot);
    let v = eng.ent(own)?;
    let eyes = v.origin + v.view_ofs;
    let to = eyes + forward(v.v_angle) * range;
    let hit = eng.trace_line_fmove(eyes, to, 0, Some(own));
    let far = match hit.trace.fraction < 1.0 {
        true => (hit.trace.end_pos - eyes).length(),
        false => 0.0,
    };
    Some((hit.ent, hit.trace.hitgroup, far))
}

/// `AngleVectors`, forward only.
fn forward(angles: Vec3) -> Vec3 {
    let (pitch, yaw) = (angles.x.to_radians(), angles.y.to_radians());
    Vec3::new(
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        -pitch.sin(),
    )
}

impl AmxxNativeDispatch<'_, '_> {
    fn seen(&self, slot: u8) -> Option<Seen> {
        let v = self.eng.ent(self.eng.client_edict(slot))?;
        Some(Seen {
            alive: v.deadflag == 0 && v.health > 0.0,
            bot: self.eng.is_fake_client(slot) || v.flags & FL_FAKECLIENT != 0,
            hltv: v.flags & FL_PROXY != 0,
        })
    }

    fn team_name(&self, slot: u8) -> &'static str {
        match self.hooks.get_user_team(slot) {
            1 => "TERRORIST",
            2 => "CT",
            3 => "SPECTATOR",
            _ => "UNASSIGNED",
        }
    }

    /// The clients in the game, with those that are still connecting on request.
    fn present(&self, connecting: bool) -> Vec<u8> {
        let here = |s: &u8| {
            self.connected_slot(i32::from(*s) + 1).is_some()
                || (connecting && self.state.arrivals[usize::from(*s)].connecting)
        };
        (0..self.eng.max_clients()).filter(here).collect()
    }

    fn get_players(&self, vm: &mut PawnVm, p: i32) -> Res {
        let args = vm.param_count(p)?;
        let flags = if args >= 3 {
            parse_amxx_flags(&vm.param_string(p, 3)?)
        } else {
            0
        };
        let wanted = if args >= 4 {
            vm.param_string(p, 4)?
        } else {
            String::new()
        };
        let any_case = flags & list::ANY_CASE != 0;
        let to = vm.param(p, 1)?;
        let mut n = 0;
        for slot in self.present(flags & list::CONNECTING != 0) {
            let Some(c) = self.seen(slot) else {
                continue;
            };
            let without = if c.alive {
                list::NO_ALIVE
            } else {
                list::NO_DEAD
            } | if c.bot {
                list::NO_BOTS
            } else {
                list::NO_HUMANS
            } | if c.hltv { list::NO_HLTV } else { 0 };
            let name = self.eng.client_key(slot, "name").unwrap_or("");
            if flags & without != 0
                || (flags & list::TEAM != 0 && !same(self.team_name(slot), &wanted, any_case))
                || (flags & list::NAME_PART != 0 && !holds(name, &wanted, any_case))
            {
                continue;
            }
            vm.write_cell(to + n * 4, i32::from(slot) + 1)?;
            n += 1;
        }
        vm.write_cell(vm.param(p, 2)?, n)?;
        Ok(1)
    }

    fn find_player(&self, vm: &PawnVm, p: i32, flags: i32) -> Res {
        let wanted = if flags & find::TEXT != 0 {
            vm.param_string(p, 2)?
        } else {
            String::new()
        };
        let by_id = flags & (find::TEXT | find::USERID) == find::USERID;
        let userid = if by_id {
            vm.read_cell(vm.param(p, 2)?)?
        } else {
            0
        };
        let any_case = flags & find::ANY_CASE != 0;
        let mut found = 0;
        for slot in self.present(flags & find::CONNECTING != 0) {
            let Some(c) = self.seen(slot) else {
                continue;
            };
            let without = if c.alive {
                find::NO_ALIVE
            } else {
                find::NO_DEAD
            } | if c.bot {
                find::NO_BOTS
            } else {
                find::NO_HUMANS
            };
            let name = self.eng.client_key(slot, "name").unwrap_or("");
            let authid = if c.bot {
                "BOT"
            } else {
                self.eng.client_auth_id(slot)
            };
            let fits = |flag: i32, holds: &dyn Fn() -> bool| flags & flag == 0 || holds();
            if flags & without == 0
                && fits(find::NAME, &|| same(name, &wanted, any_case))
                && fits(find::NAME_PART, &|| holds(name, &wanted, any_case))
                && fits(find::AUTHID, &|| same(authid, &wanted, any_case))
                && fits(find::USERID, &|| self.eng.client_userid(slot) == userid)
                && fits(find::IP, &|| {
                    self.eng.client_ip_port(slot).starts_with(&wanted)
                })
                && fits(find::TEAM, &|| {
                    same(self.team_name(slot), &wanted, any_case)
                })
            {
                found = i32::from(slot) + 1;
                if flags & find::LAST == 0 {
                    break;
                }
            }
        }
        Ok(found)
    }

    /// `get_user_origin`: feet, eyes, or the point looked at from one of them.
    fn get_user_origin(&self, vm: &mut PawnVm, p: i32) -> Res {
        let slot = self.player_or_nobody(vm, p, 1)?;
        let mode = vm.param_or(p, 3, 0)?;
        if !(0..=3).contains(&mode) {
            let text = format!("Origin mode {mode} is not supported by this host");
            return Err(AmxError::Native(text));
        }
        let Some((slot, v)) = slot.and_then(|s| Some((s, self.eng.ent(self.eng.client_edict(s))?)))
        else {
            return Ok(0);
        };
        let mut at = v.origin;
        if mode % 2 == 1 {
            at += v.view_ofs;
        }
        if mode > 1 {
            let to = at + forward(v.v_angle) * 9999.0;
            let own = Some(self.eng.client_edict(slot));
            let t = self.eng.trace_line_fmove(at, to, 0, own).trace;
            at = if t.fraction < 1.0 {
                t.end_pos
            } else {
                Vec3::ZERO
            };
        }
        let out = vm.param(p, 2)?;
        for (i, x) in at.to_array().into_iter().enumerate() {
            vm.write_cell(out + i as i32 * 4, x as i32)?;
        }
        Ok(1)
    }

    fn get_user_aiming(&self, vm: &mut PawnVm, p: i32) -> Res {
        let slot = self.player_or_nobody(vm, p, 1)?;
        let (id, body) = (vm.param(p, 2)?, vm.param(p, 3)?);
        let range = vm.param_or(p, 4, 9999)? as f32;
        let Some((hit, hitgroup, far)) = slot.and_then(|s| aim(self.eng, s, range)) else {
            vm.write_cell(id, 0)?;
            vm.write_cell(body, 0)?;
            return Ok(0);
        };
        vm.write_cell(id, hit.map_or(0, |e| i32::from(e.index)))?;
        vm.write_cell(body, hitgroup)?;
        Ok(far.to_bits() as i32)
    }

    /// A client's command as the plugins see it. True: the game must not get it.
    pub(crate) fn client_command(&mut self, vm: &mut PawnVm, slot: u8, argv: &[String]) -> bool {
        let before = std::mem::replace(&mut self.state.current_argv, argv.to_vec());
        let kept = self.command_of_client(vm, slot, argv);
        self.state.current_argv = before;
        kept
    }

    fn command_of_client(&mut self, vm: &mut PawnVm, slot: u8, argv: &[String]) -> bool {
        let id = i32::from(slot) + 1;
        for i in 0..self.peers.len() {
            let ret = self.call_with_cells(vm, i, "client_command", &[id]);
            if ret.is_some_and(|r| r & PLUGIN_HANDLED != 0) {
                return true;
            }
        }
        let arg = argv.get(1).map_or("", String::as_str);
        let of_client = self.state.clcmds.iter().chain(&self.state.concmds);
        let mut fits: Vec<_> = of_client
            .filter(|c| command_matches(&c.command, &argv[0], arg))
            .map(|c| (c.cid, c.plugin_idx, c.callback.clone(), c.flags.max(0)))
            .collect();
        fits.sort_by_key(|c| c.0);
        let mut kept = false;
        for (cid, plugin, func, flags) in fits {
            let ret = self
                .call_with_cells(vm, plugin, &func, &[id, flags, cid])
                .unwrap_or(0);
            kept |= ret & PLUGIN_HANDLED_MAIN != 0;
            if ret & PLUGIN_HANDLED != 0 {
                return true;
            }
        }
        if argv[0].eq_ignore_ascii_case("menuselect") {
            kept |= self.menu_select(vm, slot, arg.parse().unwrap_or(0));
        }
        kept
    }

    /// The client of an argument: an error for a number no client can have, `None` for one that
    /// is not in the game.
    fn player_or_nobody(&self, vm: &PawnVm, p: i32, index: usize) -> Result<Option<u8>, AmxError> {
        let id = vm.param(p, index)?;
        match self.valid_slot(id) {
            Some(_) => Ok(self.connected_slot(id)),
            None => Err(AmxError::Native(format!("Invalid player id {id}"))),
        }
    }

    /// `Function "x" was not found`, unless the plugin has it.
    pub(crate) fn need_public(&self, vm: &PawnVm, name: &str) -> Result<(), AmxError> {
        match vm.find_public(name) {
            Some(_) => Ok(()),
            None => Err(AmxError::Native(format!(
                "Function \"{name}\" was not found"
            ))),
        }
    }
}

/// Command and arguments of `engclient_cmd` and `amxclient_cmd`; empty ones are not there.
fn words(vm: &PawnVm, p: i32) -> Result<Vec<String>, AmxError> {
    let mut argv = vec![vm.param_string(p, 2)?];
    for i in 3..=vm.param_count(p)?.min(4) {
        argv.push(vm.param_string(p, i)?);
    }
    while argv.len() > 1 && argv.last().is_some_and(String::is_empty) {
        argv.pop();
    }
    Ok(argv)
}

fn has_class(eng: &EngineApi<'_>, name: &str) -> bool {
    eng.find_by_classname(None, name).is_some()
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("get_players", |d, vm, p| d.get_players(vm, p)),
    ("find_player", |d, vm, p| {
        let flags = parse_amxx_flags(&vm.param_string(p, 1)?);
        d.find_player(vm, p, flags)
    }),
    ("find_player_ex", |d, vm, p| {
        d.find_player(vm, p, vm.param(p, 1)?)
    }),
    ("get_user_origin", |d, vm, p| d.get_user_origin(vm, p)),
    ("get_user_aiming", |d, vm, p| d.get_user_aiming(vm, p)),
    ("get_user_weapons", |d, vm, p| {
        let Some(slot) = d.player_or_nobody(vm, p, 1)? else {
            return Ok(0);
        };
        let have = (d.hooks.user_weapons(slot) & 0x7fff_ffff) as i32;
        let (list, num) = (vm.param(p, 2)?, vm.param(p, 3)?);
        let mut n = vm.read_cell(num)?;
        for weapon in (1..MAX_WEAPONS - 1).filter(|w| have & 1 << w != 0) {
            vm.write_cell(list + n * 4, weapon)?;
            n += 1;
        }
        vm.write_cell(num, n)?;
        Ok(have)
    }),
    ("user_has_weapon", |d, vm, p| {
        let Some(slot) = d.valid_slot(vm.param(p, 1)?) else {
            return Err(AmxError::Native(format!(
                "Invalid player id {}",
                vm.param(p, 1)?
            )));
        };
        let have = d.hooks.user_weapons(slot);
        let bit = 1u32.wrapping_shl(vm.param(p, 2)? as u32);
        let change = match (vm.param_or(p, 3, -1)?, have & bit != 0) {
            (-1, has) => return Ok(i32::from(has)),
            (0, true) | (1, false) => have ^ bit,
            _ => return Ok(0),
        };
        d.hooks.set_user_weapons(slot, change);
        Ok(1)
    }),
    ("get_user_ammo", |d, vm, p| {
        let Some(slot) = d.player_or_nobody(vm, p, 1)? else {
            return Ok(0);
        };
        let weapon = vm.param(p, 2)?;
        let Some(id) = u8::try_from(weapon)
            .ok()
            .filter(|w| (1..MAX_WEAPONS as u8).contains(w))
        else {
            return Err(AmxError::Native(format!("Invalid weapon id {weapon}")));
        };
        vm.write_cell(vm.param(p, 3)?, d.hooks.get_weapon_clip(slot, id))?;
        vm.write_cell(vm.param(p, 4)?, d.hooks.get_user_bpammo(slot, id))?;
        Ok(1)
    }),
    ("emit_sound", |d, vm, p| {
        let ents = match vm.param(p, 1)? {
            0 => d
                .present(false)
                .into_iter()
                .map(|s| d.eng.client_edict(s))
                .collect(),
            ent => d.resolve_edict(ent).into_iter().collect::<Vec<_>>(),
        };
        let sample = vm.param_string(p, 3)?;
        let (volume, reach) = (vm.param_f32(p, 4)?, vm.param_f32(p, 5)?);
        let (channel, flags, pitch) = (vm.param(p, 2)?, vm.param(p, 6)?, vm.param(p, 7)?);
        for ent in ents {
            d.eng
                .emit_sound_flags(ent, channel, &sample, volume, reach, flags, pitch);
        }
        Ok(1)
    }),
    ("precache_event", |d, vm, p| {
        let name = d.state.format_str(vm, p, 2, 3, None)?;
        Ok(i32::from(d.eng.precache_event(&name)))
    }),
    ("force_unmodified", |d, vm, p| {
        let mins = read_amx_vec3(vm, vm.param(p, 2)?)?.to_array();
        let maxs = read_amx_vec3(vm, vm.param(p, 3)?)?.to_array();
        let force = match vm.param(p, 1)? {
            0 => ForceUnmodified::ExactFile,
            1 => ForceUnmodified::ModelSameBounds,
            2 => ForceUnmodified::ModelSpecifyBounds { mins, maxs },
            _ => return Ok(0),
        };
        d.eng.force_unmodified(&vm.param_string(p, 4)?, force);
        Ok(1)
    }),
    ("has_map_ent_class", |d, vm, p| {
        let name = vm.param_string(p, 1)?;
        Ok(i32::from(
            d.state.map_classes.contains(&name) || has_class(d.eng, &name),
        ))
    }),
    ("get_user_msgname", |d, vm, p| {
        let id = u8::try_from(vm.param(p, 1)?).ok();
        let known = id.and_then(|id| d.eng.usermsg_registry().get_by_id(id));
        let Some(name) = known.map(|m| m.name.clone()) else {
            return Ok(0);
        };
        crate::players::put(vm, p, 2, name.as_bytes())
    }),
    ("console_cmd", |d, vm, p| {
        let slot = d.valid_slot(vm.param(p, 1)?);
        let text = d.state.format_str(vm, p, 2, 3, slot)?;
        match slot {
            None => d.eng.server_command(&text),
            Some(s) if d.connected_slot(i32::from(s) + 1).is_some() && !d.eng.is_fake_client(s) => {
                d.eng.stufftext(s, &format!("{text}\n"));
            }
            Some(_) => {}
        }
        Ok(text.len() as i32 + 1)
    }),
    ("engclient_cmd", |d, vm, p| {
        let argv = words(vm, p)?;
        for slot in d.targets(vm, p, 1)? {
            d.hooks.run_client_command(slot, d.eng, &argv);
        }
        Ok(1)
    }),
    ("amxclient_cmd", |d, vm, p| {
        let argv = words(vm, p)?;
        for slot in d.targets(vm, p, 1)? {
            if !d.client_command(vm, slot, &argv) {
                d.hooks.run_client_command(slot, d.eng, &argv);
            }
        }
        Ok(1)
    }),
    // The game's own logging function, so the plugins hear the line.
    ("elog_message", |d, vm, p| {
        let text = d.state.format_str(vm, p, 1, 2, None)?;
        d.eng.log_print(&text);
        Ok(text.len() as i32)
    }),
    // A stop for a debugger, which the original's release build does not have either.
    ("int3", |_, _, _| Ok(0)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registered_command_may_name_its_argument() {
        for (registered, command, arg, fits) in [
            ("amx_menu", "AMX_MENU", "x", true),
            ("say /menu", "say", "/menu", true),
            ("say /menu", "say", "/menus", false),
            ("say", "say", "/menu", true),
            ("say ", "say", "", true),
            ("say", "say_team", "", false),
        ] {
            assert_eq!(
                command_matches(registered, command, arg),
                fits,
                "{registered}"
            );
        }
    }

    #[test]
    fn forward_is_where_the_eyes_look() {
        let close = |a: Vec3, b: Vec3| (a - b).length() < 1e-6;
        assert!(close(forward(Vec3::ZERO), Vec3::X));
        assert!(close(forward(Vec3::new(0.0, 90.0, 0.0)), Vec3::Y));
        assert!(close(forward(Vec3::new(90.0, 0.0, 0.0)), Vec3::NEG_Z));
    }
}
