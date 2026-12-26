//! Natives about clients, admin entries, maps and the server log that need no module.

use cs_engine::{EngineApi, MsgDest};

use crate::format::PlayerIdent;
use crate::natives::{AmxxCsHooks, AmxxHostState, AmxxNativeDispatch};
use crate::plugins::Arg;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// Longest text of `show_motd`, and what goes into one message of it.
const MOTD_MAX: usize = 1919;
const MOTD_PART: usize = 175;

/// `admins_push`.
#[derive(Debug, Clone)]
pub(crate) struct AdminEntry {
    auth: Vec<u8>,
    password: Vec<u8>,
    access: i32,
    flags: i32,
}

/// When a client came: the start of the connection and the entry into the game, in map time.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Arrival {
    pub(crate) connecting: bool,
    pub(crate) connected: f64,
    pub(crate) entered: f64,
}

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

pub(crate) fn put(vm: &mut PawnVm, p: i32, out: usize, s: &[u8]) -> Res {
    let max = vm.param(p, out + 1)?.max(0) as usize;
    let addr = vm.param(p, out)?;
    Ok(vm.set_bytes(addr, s, max)? as i32)
}

impl AmxxHostState {
    /// Learns name, id and team of the client again.
    pub(crate) fn refresh_player(
        &mut self,
        eng: &EngineApi<'_>,
        hooks: &dyn AmxxCsHooks,
        slot: u8,
    ) {
        let team = match hooks.get_user_team(slot) {
            1 => "TERRORIST",
            2 => "CT",
            3 => "SPECTATOR",
            _ => "",
        };
        let name = eng.client_key(slot, "name").unwrap_or("");
        let authid = if eng.is_fake_client(slot) {
            "BOT"
        } else {
            eng.client_auth_id(slot)
        };
        let userid = eng.client_userid(slot);
        let known = &mut self.players[usize::from(slot)];
        if known.name != name || known.authid != authid || known.team != team {
            *known = PlayerIdent {
                name: name.to_string(),
                authid: authid.to_string(),
                team: team.to_string(),
                userid,
            };
        }
        known.userid = userid;
    }
}

impl AmxxNativeDispatch<'_, '_> {
    /// The client of an argument, who must be connected.
    pub(crate) fn player(&self, vm: &PawnVm, p: i32, index: usize) -> Result<u8, AmxError> {
        let id = vm.param(p, index)?;
        if self.valid_slot(id).is_none() {
            return fail(format!("Invalid player id {id}"));
        }
        let here = |s: &u8| self.state.arrivals[usize::from(*s)].connecting;
        let slot = self.connected_slot(id).or(self.valid_slot(id).filter(here));
        slot.map_or_else(|| fail(format!("Player {id} is not connected")), Ok)
    }

    /// The clients an argument means: 0 stands for all in the game.
    pub(crate) fn targets(&self, vm: &PawnVm, p: i32, index: usize) -> Result<Vec<u8>, AmxError> {
        if vm.param(p, index)? != 0 {
            return Ok(vec![self.player(vm, p, index)?]);
        }
        let all = 0..self.eng.max_clients();
        Ok(all
            .filter(|&s| self.connected_slot(i32::from(s) + 1).is_some())
            .collect())
    }

    /// `UTIL_ShowMOTD`: the text in parts, with the header in place of the server's name.
    fn motd(&mut self, slot: u8, text: &[u8], header: &str) {
        let line = |s: &[u8]| [s, &[0]].concat();
        let to = MsgDest::One(slot);
        self.eng
            .send_raw_usermsg(to, "ServerName", &line(header.as_bytes()));
        let parts = text.chunks(MOTD_PART).count();
        for (i, part) in text.chunks(MOTD_PART).enumerate() {
            let last = u8::from(i + 1 == parts);
            self.eng
                .send_raw_usermsg(to, "MOTD", &line(&[&[last], part].concat()));
        }
        let host = self.eng.cvar_str("hostname").unwrap_or_default();
        self.eng
            .send_raw_usermsg(to, "ServerName", &line(host.as_bytes()));
    }
}

/// `UTIL_IntToString`, spelling included: the words are names of sounds.
fn words(value: i32) -> String {
    const WORDS: [&str; 30] = [
        "zero ",
        "one ",
        "two ",
        "three ",
        "four ",
        "five ",
        "six ",
        "seven ",
        "eight ",
        "nine ",
        "ten ",
        "eleven ",
        "twelve ",
        "thirteen ",
        "fourteen ",
        "fifteen ",
        "sixteen ",
        "seventeen ",
        "eighteen ",
        "nineteen ",
        "twenty ",
        "thirty ",
        "fourty ",
        "fifty ",
        "sixty ",
        "seventy ",
        "eighty ",
        "ninety ",
        "hundred ",
        "thousand ",
    ];
    let value = value.unsigned_abs() as usize;
    let (thousands, hundreds) = (value / 1000, value % 1000 / 100);
    let (tens, units) = (value % 100 / 10, value % 10);
    let mut out = String::new();
    if thousands > 0 {
        out += WORDS.get(thousands).unwrap_or(&"");
        out += WORDS[29];
    }
    if hundreds > 0 {
        out += WORDS[hundreds];
        out += WORDS[28];
    }
    match tens {
        0 => {}
        1 => out += WORDS[10 + units],
        _ => out += WORDS[18 + tens],
    }
    if tens != 1 && (units > 0 || value == 0) {
        out += WORDS[units];
    }
    out
}

/// Name, userid, authid, team.
type LogUser<'a> = (&'a [u8], i32, &'a [u8], &'a [u8]);

/// `"Name<userid><authid><team>"`: the last three pairs of brackets count.
fn log_user(text: &[u8]) -> Option<LogUser<'_>> {
    let mut rest = text;
    let mut parts = [&b""[..]; 3];
    for part in parts.iter_mut().rev() {
        let inner = rest.strip_suffix(b">")?;
        let open = inner.iter().rposition(|&c| c == b'<')?;
        (rest, *part) = (&inner[..open], &inner[open + 1..]);
    }
    let userid = std::str::from_utf8(parts[0]).ok()?.parse().unwrap_or(0);
    Some((rest, userid, parts[1], parts[2]))
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("get_user_info", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let key = vm.param_string(p, 2)?;
        let value = d.eng.client_key(slot, &key).unwrap_or("").to_string();
        put(vm, p, 3, value.as_bytes())
    }),
    ("set_user_info", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        let (key, value) = (vm.param_string(p, 2)?, vm.param_string(p, 3)?);
        d.eng.set_client_key(slot, &key, &value);
        Ok(1)
    }),
    // What the console and other plugins set counts before the folders of the start.
    ("get_localinfo", |d, vm, p| {
        let key = vm.param_string(p, 1)?;
        let set = d.eng.local_info(&key).map(str::to_string);
        let value = set.or_else(|| d.state.localinfo.get(&key).cloned());
        put(vm, p, 2, value.unwrap_or_default().as_bytes())
    }),
    ("set_localinfo", |d, vm, p| {
        let (key, value) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        d.state.set_localinfo(&key, &value);
        let _ = d.eng.set_local_info(&key, &value);
        Ok(1)
    }),
    ("is_user_connecting", |d, vm, p| {
        let slot = d.valid_slot(vm.param(p, 1)?);
        Ok(slot.map_or(0, |s| {
            i32::from(d.state.arrivals[usize::from(s)].connecting)
        }))
    }),
    ("is_user_authorized", |d, vm, p| {
        let slot = d.valid_slot(vm.param(p, 1)?);
        Ok(slot.map_or(0, |s| i32::from(d.state.authorized_slots[usize::from(s)])))
    }),
    ("get_user_time", |d, vm, p| {
        let Some(slot) = d.connected_slot(vm.param(p, 1)?) else {
            return Ok(0);
        };
        let a = d.state.arrivals[usize::from(slot)];
        let since = if vm.param_or(p, 2, 0)? != 0 {
            a.entered
        } else {
            a.connected
        };
        Ok((d.eng.clock() - since).max(0.0) as i32)
    }),
    ("engclient_print", |d, vm, p| {
        let to = d.targets(vm, p, 1)?;
        let text = d.state.format_str(vm, p, 3, 4, None)?;
        for slot in to {
            match vm.param(p, 2)? {
                1 => d.eng.center_print(slot, &text),
                _ => d.eng.client_print(slot, &format!("{text}\n")),
            }
        }
        Ok(text.len() as i32)
    }),
    ("log_message", |d, vm, p| {
        let text = d.state.format_str(vm, p, 1, 2, None)?;
        d.eng.log_print_unwatched(&text);
        Ok(text.len() as i32)
    }),
    ("is_map_valid", |d, vm, p| {
        let name = vm.param_string(p, 1)?;
        Ok(i32::from(d.eng.map_exists(&name)))
    }),
    ("engine_changelevel", |d, vm, p| {
        let map = vm.param_string(p, 1)?;
        for i in 0..d.peers.len() {
            let mut args = [Arg::text(map.as_bytes(), None)];
            if d.call_public(vm, i, "server_changelevel", &mut args)
                .is_some_and(|r| r > 0)
            {
                return Ok(0);
            }
        }
        Ok(i32::from(d.eng.change_level(&map)))
    }),
    ("show_motd", |d, vm, p| {
        let text = vm.param_bytes(p, 2)?;
        let file = std::str::from_utf8(&text)
            .ok()
            .filter(|t| !t.contains('\n'));
        let mut text = file.and_then(|f| d.state.fs().read(f)).unwrap_or(text);
        text.truncate(MOTD_MAX);
        let mut header = vm.param_string(p, 3)?;
        if header.is_empty() {
            header = d.eng.cvar_str("hostname").unwrap_or_default();
        }
        header.truncate(header.floor_char_boundary(MOTD_PART));
        for slot in d.targets(vm, p, 1)? {
            d.motd(slot, &text, &header);
        }
        Ok(1)
    }),
];

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("admins_push", |s, vm, p| {
        s.admin_entries.push(AdminEntry {
            auth: vm.param_bytes(p, 1)?,
            password: vm.param_bytes(p, 2)?,
            access: vm.param(p, 3)?,
            flags: vm.param(p, 4)?,
        });
        Ok(0)
    }),
    ("admins_flush", |s, _, _| {
        s.admin_entries.clear();
        Ok(0)
    }),
    ("admins_num", |s, _, _| Ok(s.admin_entries.len() as i32)),
    ("admins_lookup", |s, vm, p| {
        let i = usize::try_from(vm.param(p, 1)?).unwrap_or(usize::MAX);
        let Some(a) = s.admin_entries.get(i) else {
            return fail("Invalid admins num");
        };
        match vm.param(p, 2)? {
            0 => put(vm, p, 3, &a.auth).map(|_| 0),
            1 => put(vm, p, 3, &a.password).map(|_| 0),
            2 => Ok(a.access),
            3 => Ok(a.flags),
            _ => Ok(0),
        }
    }),
    ("get_modname", |_, vm, p| put(vm, p, 1, b"cstrike")),
    ("num_to_word", |_, vm, p| {
        let text = words(vm.param(p, 1)?);
        put(vm, p, 2, text.as_bytes())
    }),
    ("arrayset", |_, vm, p| {
        let (addr, value) = (vm.param(p, 1)?, vm.param(p, 2)?);
        for i in 0..vm.param(p, 3)? {
            vm.write_cell(addr + i * 4, value)?;
        }
        Ok(1)
    }),
    ("get_distance", |_, vm, p| {
        let (a, b) = (vm.param(p, 1)?, vm.param(p, 2)?);
        let mut sum = 0.0;
        for i in 0..3 {
            let side = vm
                .read_cell(a + i * 4)?
                .wrapping_sub(vm.read_cell(b + i * 4)?);
            sum += f64::from(side) * f64::from(side);
        }
        Ok(sum.sqrt() as i32)
    }),
    ("get_distance_f", |_, vm, p| {
        let a = crate::natives::read_amx_vec3(vm, vm.param(p, 1)?)?;
        let b = crate::natives::read_amx_vec3(vm, vm.param(p, 2)?)?;
        Ok((a - b).length().to_bits() as i32)
    }),
    ("parse_loguser", |_, vm, p| {
        let text = vm.param_bytes(p, 1)?;
        let Some((name, userid, authid, team)) = log_user(&text) else {
            return fail("Invalid log user string");
        };
        let count = vm.param_count(p)?;
        put(vm, p, 2, name)?;
        if count >= 4 {
            vm.write_cell(vm.param(p, 4)?, userid)?;
        }
        if count >= 6 && vm.param(p, 6)? > 0 {
            put(vm, p, 5, authid)?;
        }
        if count >= 8 && vm.param(p, 8)? > 0 {
            put(vm, p, 7, team)?;
        }
        Ok(1)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_words() {
        for (n, text) in [
            (0, "zero "),
            (14, "fourteen "),
            (40, "fourty "),
            (101, "one hundred one "),
            (-1990, "one thousand nine hundred ninety "),
            (i32::MIN, "thousand six hundred fourty eight "),
        ] {
            assert_eq!(words(n), text);
        }
    }

    #[test]
    fn names_may_hold_brackets() {
        let user = log_user(b"a<b><7><STEAM_0:1:2><CT>").unwrap();
        assert_eq!(user, (&b"a<b>"[..], 7, &b"STEAM_0:1:2"[..], &b"CT"[..]));
        assert_eq!(log_user(b"World"), None);
    }
}
