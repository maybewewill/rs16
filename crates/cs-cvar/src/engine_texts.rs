//! Texts of engine commands that a server's console and a client print alike.

use crate::{CVar, CVarFlags};

/// `Host_Version_f` (hw.dll `0x101d08a0`). The dedicated server's engine was built six minutes
/// before the client's, and has no `Stdio` in its version.
pub fn version(build: i32, dedicated: bool) -> String {
    let (exe, time) = if dedicated {
        ("1.1.2.7", "19:00:16")
    } else {
        ("1.1.2.7/Stdio", "19:06:31")
    };
    format!(
        "Protocol version 48\nExe version {exe} (cstrike)\nExe build: {time} Oct  7 2024 ({build})\n"
    )
}

/// What `cvarlist` is asked for: `-a` archived ones, `-s` the server's, `log`, a beginning.
#[derive(Debug, Default)]
pub struct CvarListArgs {
    pub archive_only: bool,
    pub server_only: bool,
    pub log: bool,
    pub partial: Option<String>,
    /// The last line names the beginning of the names only when it stood alone.
    pub alone: bool,
}

impl CvarListArgs {
    pub fn parse(args: &[String]) -> Self {
        let mut out = Self {
            alone: args.len() == 1,
            ..Self::default()
        };
        // Only the first word is looked at, and a second one after `log` (hw.dll `0x101bd690`).
        match args {
            [first, ..] if first == "-a" => out.archive_only = true,
            [first, ..] if first == "-s" => out.server_only = true,
            [first, rest @ ..] if first.eq_ignore_ascii_case("log") => {
                out.log = true;
                if let [name] = rest {
                    out.partial = Some(name.to_ascii_lowercase());
                }
            }
            [first, ..] => out.partial = Some(first.to_ascii_lowercase()),
            [] => {}
        }
        out
    }
}

/// One line of `cvarlist` (hw.dll `0x101bd570`): the value as a number, whatever the text says.
fn cvar_line(c: &CVar) -> String {
    let value = crate::q_atof(&c.public_rules_value());
    let value = if value.trunc() == value {
        format!("{:>8}", value as i32)
    } else {
        format!("{value:>8.3}")
    };
    let mut flags = String::new();
    for (flag, mark) in [
        (CVarFlags::ARCHIVE, ", a"),
        (CVarFlags::SERVER, ", sv"),
        (CVarFlags::USERINFO, ", i"),
    ] {
        if c.flags.contains(flag) {
            flags.push_str(mark);
        }
    }
    format!("{:<15} : {value}{flags}\n", c.name)
}

/// `Cvar_List_f` (`swds.dll:0x101bd940..0x101bdbe8`): the whole answer, and its lines alone as
/// `cvarlist log` writes them to the file.
pub fn cvar_list<'a>(
    cvars: impl Iterator<Item = &'a CVar>,
    args: &CvarListArgs,
) -> (String, String) {
    let mut found: Vec<&CVar> = cvars
        .filter(|c| !args.archive_only || c.flags.contains(CVarFlags::ARCHIVE))
        .filter(|c| !args.server_only || c.flags.contains(CVarFlags::SERVER))
        .filter(|c| {
            args.partial
                .as_ref()
                .is_none_or(|p| c.name.to_ascii_lowercase().starts_with(p.as_str()))
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let lines: String = found.iter().map(|c| cvar_line(c)).collect();
    let text = list(
        "CVar List",
        "CVars",
        "CvarList",
        &lines,
        found.len(),
        args.partial.as_ref().filter(|_| args.alone),
    );
    (text, lines)
}

/// `Cmd_List_f` (`swds.dll:0x101b5940..0x101b5b6f`), like [`cvar_list`].
pub fn cmd_list<'a>(
    names: impl Iterator<Item = &'a str>,
    partial: &Option<String>,
    alone: bool,
) -> (String, String) {
    let mut found: Vec<&str> = names
        .filter(|n| partial.as_ref().is_none_or(|p| n.starts_with(p.as_str())))
        .collect();
    found.sort_unstable();
    found.dedup();
    let lines: String = found.iter().map(|n| format!("{n:<16.16}\n")).collect();
    let text = list(
        "Command List",
        "Commands",
        "CmdList",
        &lines,
        found.len(),
        partial.as_ref().filter(|_| alone),
    );
    (text, lines)
}

fn list(
    title: &str,
    what: &str,
    command: &str,
    lines: &str,
    count: usize,
    partial: Option<&String>,
) -> String {
    let total = match partial {
        Some(p) => {
            let p: String = p
                .chars()
                .map(|c| if c.is_control() { '?' } else { c })
                .collect();
            format!("{count:>3} {what} for [{p}]")
        }
        None => format!("{count:>3} Total {what}"),
    };
    format!("{title}\n--------------\n{lines}--------------\n{total}\n{command} ? for syntax\n")
}

/// `cvarlist ?` and `cmdlist ?`. A dedicated server says only the last line.
pub fn list_help(cvars: bool, dedicated: bool) -> String {
    let (name, what, file) = if cvars {
        ("CvarList", "cvars", "cvarlist.txt")
    } else {
        ("CmdList", "commands", "cmdlist.txt")
    };
    let log = format!("{name} log [Partial] : Logs {what} to file \"{file}\" in the gamedir.\n");
    if dedicated {
        return log;
    }
    format!(
        "{name}           : List all {what}\n{name} [Partial] : List {what} starting with 'Partial'\n{log}"
    )
}

/// `Host_Maps_f` and `COM_ListMaps` (hw.dll `0x101ce290`, `0x101b7fc0`): the maps whose file
/// name starts with the text; `*` is every one.
pub fn maps(args: &[String], maps: &[String]) -> String {
    let [wanted] = args else {
        return "Usage:  maps <substring>\nmaps * for full listing\n".to_string();
    };
    let prefix = if wanted == "*" {
        String::new()
    } else {
        wanted.to_ascii_lowercase()
    };
    let mut list: Vec<&String> = maps.iter().collect();
    list.sort();
    list.dedup();
    let mut out = String::from("-------------\n");
    for map in list {
        let file = format!("{map}.bsp");
        if file.to_ascii_lowercase().starts_with(&prefix) {
            out.push_str(&file);
            out.push('\n');
        }
    }
    out
}

/// What the client itself says to a server's command while it runs no server. `None`: it is not
/// one of them, or this program has a server to ask.
pub fn without_server(tokens: &[String], running: bool) -> Option<String> {
    let (name, args) = tokens.split_first().filter(|_| !running)?;
    let name = name.to_ascii_lowercase();
    let text = match (name.as_str(), args) {
        ("users" | "user", _) => format!("Can't '{name}', not running a server"),
        ("kick", []) => "usage:  kick < name > | < # userid >".into(),
        ("changelevel2", []) => {
            "changelevel2 <levelname> : continue game on a new level in the unit".into()
        }
        ("changelevel" | "changelevel2", _) => "Only the server may changelevel".into(),
        ("setmaster", _) => "Usage:\nSetmaster unavailable, start a server first.".into(),
        ("serverinfo", []) => format!("Server info settings:\n{:<20}cstrike", "*gamedir"),
        ("localinfo", []) => "Local info settings:".into(),
        ("stats", _) => "CPU   In    Out   Uptime  Users   FPS    Players\n \
                         0.00  0.00  0.00       0     0    0.00       0"
            .into(),
        ("banid", [] | [_]) => {
            "Usage:  banid <minutes> <uniqueid or #userid> { kick }\nUse 0 minutes for permanent"
                .into()
        }
        ("listid", _) => "UserID filter list: empty".into(),
        ("removeid", []) => "Usage:  removeid <uniqueid | #slotnumber>".into(),
        ("removeid", [id, ..]) => format!("removeid: couldn't find {id}"),
        ("addip", [] | [_]) => {
            "Usage: addip <minutes> <ipaddress>\nUse 0 minutes for permanent".into()
        }
        ("listip", _) => "IP filter list: empty".into(),
        ("removeip", []) => "Bad filter address: ".into(),
        ("removeip", [ip, ..]) => format!("removeip: couldn't find {ip}."),
        ("log", []) => "usage:  log < on | off >\nnot currently logging".into(),
        ("logaddress" | "logaddress_add" | "logaddress_del", [] | [_]) => {
            format!("{name}:  usage\n{name} ip port")
        }
        (
            "serverinfo" | "localinfo" | "banid" | "addip" | "log" | "logaddress"
            | "logaddress_add" | "logaddress_del" | "resetrcon" | "writeid" | "writeip"
            | "motd_write",
            _,
        ) => String::new(),
        _ => return None,
    };
    Some(text)
}

/// Why `exec` does not even look for a file of this name (hw.dll `0x101b5940`).
pub fn exec_refusal(name: &str) -> Option<String> {
    let bad = name.is_empty() || name.starts_with('/');
    if bad
        || ["\\", ":", "~", ".."]
            .iter()
            .any(|part| name.contains(part))
    {
        return Some(format!("exec {name}: invalid path."));
    }
    if name.matches('.').count() > 1 {
        return Some(format!("exec {name}: invalid filename."));
    }
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    if !ending.eq_ignore_ascii_case("cfg") && !ending.eq_ignore_ascii_case("rc") {
        return Some(format!("exec {name}: not a .cfg or .rc file"));
    }
    None
}

/// Files that may be missing without a word.
pub fn exec_may_be_missing(name: &str) -> bool {
    [
        "autoexec.cfg",
        "userconfig.cfg",
        "hw/opengl.cfg",
        "joystick.cfg",
        "game.cfg",
    ]
    .iter()
    .any(|file| name.contains(file))
}

/// `motd`: the file of the cvar `motdfile` (hw.dll `0x101ce490`).
pub fn motd(file: &str, read: impl FnOnce(&str) -> Option<Vec<u8>>) -> String {
    if file.starts_with('/') || [":", "..", "\\"].iter().any(|part| file.contains(part)) {
        return format!("Unable to open {file} (contains illegal characters)");
    }
    let ending = file.rsplit_once('.').map_or("", |(_, ending)| ending);
    if !ending.eq_ignore_ascii_case("txt") {
        return format!("Invalid motdfile name {file} (wrong file extension, must be .txt)");
    }
    match read(file) {
        Some(text) if text.is_empty() => String::new(),
        Some(text) => format!("motd:{}", String::from_utf8_lossy(&text)),
        None => format!("Unable to open {file}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_list_helps_have_the_colon_of_the_original() {
        let first = |cvars| list_help(cvars, false).lines().next().unwrap().to_string();
        assert_eq!(first(true), "CvarList           : List all cvars");
        assert_eq!(first(false), "CmdList           : List all commands");
    }
}
