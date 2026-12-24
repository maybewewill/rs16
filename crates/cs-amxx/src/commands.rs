//! `register_clcmd`, `register_concmd`, `register_srvcmd` and the lists of them.

use std::collections::HashMap;

use crate::natives::{AmxxHostState, AmxxNativeDispatch, CMD_CID_BASE, RegisteredCommand};
use crate::natives_modules::{format_amxx_flags, parse_amxx_flags};
use crate::players::put;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const FLAG_FILE: &str = "addons/amxmodx/configs/cmdaccess.ini";
const FLAG_HEADER: &str =
    "; This file will store the commands used by plugins, and their access level
; To change the access of a command, edit the flags beside it and then
;   change the server's map.
; Example: If I wanted to change the amx_slap access to require
;          RCON access (flag \"l\") I would change this:
;          \"amx_slap\"  \"e\" ; admincmd.amxx
;          To this:
;          \"amx_slap\"  \"l\" ; admincmd.amxx
; To disable a specific command from being used with the command manager
;   and to only use the plugin-specified access set the flag to \"!\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CmdKind {
    Client,
    Console,
    Server,
}

impl CmdKind {
    fn of(who: i32) -> Self {
        match who {
            0 => Self::Server,
            1.. => Self::Client,
            _ => Self::Console,
        }
    }
}

/// `cmdaccess.ini`: what the owner of the server wants a command to need.
#[derive(Debug, Default)]
pub(crate) struct CommandAccess {
    read: bool,
    flags: HashMap<String, String>,
}

impl CommandAccess {
    fn parse(text: &str) -> HashMap<String, String> {
        let mut flags = HashMap::new();
        for line in text.lines().filter(|l| !l.trim_start().starts_with(';')) {
            let mut quoted = line.split('"').skip(1).step_by(2);
            if let (Some(cmd), Some(access)) = (quoted.next(), quoted.next()) {
                flags
                    .entry(cmd.to_string())
                    .or_insert_with(|| access.to_string());
            }
        }
        flags
    }
}

impl AmxxHostState {
    /// The access a command gets: the one of the file, where a new command is written down.
    fn command_access(&mut self, plugin: usize, command: &str, access: i32) -> i32 {
        if self
            .localinfo
            .get("disableflagman")
            .is_some_and(|v| v != "0")
        {
            return access;
        }
        if !self.command_access.read {
            let text = self.fs().read(FLAG_FILE).unwrap_or_default();
            self.command_access.flags = CommandAccess::parse(&String::from_utf8_lossy(&text));
            self.command_access.read = true;
        }
        match self.command_access.flags.get(command).map(String::as_str) {
            Some("!") => access,
            Some(flags) => parse_amxx_flags(flags),
            None => {
                let flags = format_amxx_flags(access);
                let plugin = self.plugin_metas.get(plugin).map_or("", |m| &m.file_name);
                let line = format!("\"{command}\" \t\"{flags}\" ; {plugin}");
                if self.fs().read_path(FLAG_FILE).is_none() {
                    self.fs().append(FLAG_FILE, FLAG_HEADER);
                }
                self.fs().append(FLAG_FILE, &line);
                self.command_access.flags.insert(command.to_string(), flags);
                access
            }
        }
    }
}

impl AmxxNativeDispatch<'_, '_> {
    fn register_command(&mut self, vm: &PawnVm, p: i32, kind: CmdKind) -> Res {
        let command = vm.param_string(p, 1)?;
        let callback = vm.param_string(p, 2)?;
        self.need_public(vm, &callback)?;
        let asked = vm.param_or(p, 3, -1)?;
        // Only the first two take the switch for `cmdaccess.ini`.
        let ml = if kind == CmdKind::Server { 5 } else { 6 };
        let info = match vm.param_count(p)? {
            0..=3 => String::new(),
            _ => vm.param_string(p, 4)?,
        };
        let managed = match vm.param_or(p, 5, -1)? {
            _ if kind == CmdKind::Server => false,
            -1 => !(-2..=0).contains(&asked) && !command.starts_with("say"),
            wanted => wanted > 0,
        };
        let mut flags = asked;
        if managed {
            flags = self
                .state
                .command_access(self.plugin_idx, &command, asked.max(0));
        }
        let cid = self.state.next_cmd_id.max(CMD_CID_BASE);
        self.state.next_cmd_id = cid + 1;
        let entry = RegisteredCommand {
            cid,
            plugin_idx: self.plugin_idx,
            command: command.to_ascii_lowercase(),
            callback,
            flags,
            info,
            info_ml: vm.param_or(p, ml, 0)? != 0,
            listed: asked >= 0,
        };
        let list = match kind {
            CmdKind::Client => &mut self.state.clcmds,
            CmdKind::Console => &mut self.state.concmds,
            CmdKind::Server => &mut self.state.srvcmds,
        };
        list.push(entry);
        Ok(cid)
    }

    /// The commands a list shows to someone with these flags, by name.
    fn listed(&self, kind: CmdKind, mask: i32) -> Vec<&RegisteredCommand> {
        let s = &*self.state;
        let own: &[&[RegisteredCommand]] = match kind {
            CmdKind::Client => &[&s.clcmds, &s.concmds],
            CmdKind::Server => &[&s.srvcmds, &s.concmds],
            CmdKind::Console => &[&s.clcmds, &s.concmds, &s.srvcmds],
        };
        let runs =
            |i: usize| i == self.plugin_idx || self.peers.get(i).is_some_and(|p| p.is_running());
        let mut fit: Vec<_> = own
            .iter()
            .copied()
            .flatten()
            .filter(|c| c.listed && runs(c.plugin_idx) && (c.flags <= 0 || c.flags & mask != 0))
            .collect();
        fit.sort_by(|a, b| a.command.cmp(&b.command).then(a.cid.cmp(&b.cid)));
        fit
    }

    /// The command an id, or a place in a list, means.
    fn command_at(&self, index: i32, mask: i32, kind: CmdKind) -> Option<&RegisteredCommand> {
        if index >= CMD_CID_BASE {
            return self.state.all_commands().find(|c| c.cid == index);
        }
        let place = usize::try_from(index).ok()?;
        self.listed(kind, mask).into_iter().nth(place)
    }

    fn describe(&self, vm: &mut PawnVm, p: i32, kind: CmdKind, ml: usize) -> Res {
        let (index, mask) = (vm.param(p, 1)?, vm.param_or(p, 7, -1)?);
        let Some(c) = self.command_at(index, mask, kind) else {
            return Ok(0);
        };
        put(vm, p, 2, c.command.as_bytes())?;
        vm.write_cell(vm.param(p, 4)?, c.flags.max(0))?;
        put(vm, p, 5, c.info.as_bytes())?;
        if vm.param_count(p)? >= ml {
            vm.write_cell(vm.param(p, ml)?, i32::from(c.info_ml))?;
        }
        Ok(1)
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("register_clcmd", |d, vm, p| {
        d.register_command(vm, p, CmdKind::Client)
    }),
    ("register_concmd", |d, vm, p| {
        d.register_command(vm, p, CmdKind::Console)
    }),
    ("register_srvcmd", |d, vm, p| {
        d.register_command(vm, p, CmdKind::Server)
    }),
    ("get_concmd", |d, vm, p| {
        let kind = CmdKind::of(vm.param_or(p, 8, -1)?);
        d.describe(vm, p, kind, 9)
    }),
    ("get_clcmd", |d, vm, p| {
        d.describe(vm, p, CmdKind::Client, 8)
    }),
    ("get_srvcmd", |d, vm, p| {
        d.describe(vm, p, CmdKind::Server, 8)
    }),
    ("get_concmdsnum", |d, vm, p| {
        let kind = CmdKind::of(vm.param_or(p, 2, -1)?);
        Ok(d.listed(kind, vm.param_or(p, 1, -1)?).len() as i32)
    }),
    ("get_clcmdsnum", |d, vm, p| {
        Ok(d.listed(CmdKind::Client, vm.param(p, 1)?).len() as i32)
    }),
    ("get_srvcmdsnum", |d, vm, p| {
        Ok(d.listed(CmdKind::Server, vm.param(p, 1)?).len() as i32)
    }),
    ("get_concmd_plid", |d, vm, p| {
        let kind = CmdKind::of(vm.param(p, 3)?);
        let found = d.command_at(vm.param(p, 1)?, vm.param(p, 2)?, kind);
        Ok(found.map_or(-1, |c| c.plugin_idx as i32))
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_access_file_names_command_and_flags() {
        let text =
            "; \"amx_slap\" \"l\"\n\"amx_slap\" \t\"e\" ; admincmd.amxx\n\"amx_kick\" \"!\"\nbad\n";
        let flags = CommandAccess::parse(text);
        assert_eq!(flags.len(), 2);
        assert_eq!(flags["amx_slap"], "e");
        assert_eq!(flags["amx_kick"], "!");
        assert!(CommandAccess::parse(FLAG_HEADER).is_empty());
    }
}
