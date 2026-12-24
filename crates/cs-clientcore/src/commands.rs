//! The client's console command buffer for text the server stuffs (`svc_stufftext`): line
//! splitting, tokenizing and the allow/deny rules for commands.
//!
//! Ported from Xash3D FWGS `engine/common/cmd.c` (read 2026-11-23): `Cbuf_ExecuteCommandsFromBuffer`
//! (line splitting), `Cmd_ShouldAllowCommand` (the filter) and `Cmd_ExecuteStringWithPrivilegeCheck`
//! (the order: alias, command, cvar, forward to the server). The registry flags mirror
//! `Cmd_AddRestrictedCommand` in `engine/client/cl_main.c`.
//!
//! `svc_stufftext` itself is filtered by the retail `CL_ParseStuffText` check (hw.dll
//! `0x101aa3e0` / `0x101aaa30`, [`stufftext_allowed`]): with `cl_filterstuffcmd 0` (the retail
//! default) every command runs except a fixed deny list; aliases and `wait` live in the
//! connection's command buffer. Not ported: `cmd_scripting` `$cvar` substitution (privileged
//! text only) and conditional `:` prefixes.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::cvars::has_filtered_prefix;

/// Only the local user may run it (`CMD_PRIVILEGED`, `Cmd_AddRestrictedCommand`).
pub const CMD_PRIVILEGED: u32 = 1 << 0;
/// Refused from a stufftext while `cl_filterstuffcmd` is on (`CMD_FILTERABLE`).
pub const CMD_FILTERABLE: u32 = 1 << 1;
/// Informational: the server may run it with a stufftext. Retail is default-allow (only
/// [`CMD_PRIVILEGED`] commands and the [`stufftext_allowed`] deny list refuse a server), so
/// the flag changes nothing; it stays so shells can mark the commands they handle.
pub const CMD_STUFFTEXT_OK: u32 = 1 << 2;

/// Longest command line the buffer accepts (`MAX_CMD_LINE` is 2048 in Xash).
pub const MAX_CMD_LINE: usize = 2048;

/// An argument with the quotes it needs to stay one.
fn quoted(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '\t', ';']) {
        format!("\"{arg}\"")
    } else {
        arg.to_string()
    }
}

/// The line of a command and its arguments as tokens.
pub fn join_command(tokens: &[String]) -> String {
    let tokens: Vec<String> = tokens.iter().map(|t| quoted(t)).collect();
    tokens.join(" ")
}

/// One parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleCommand {
    pub name: String,
    pub args: Vec<String>,
}

impl ConsoleCommand {
    /// The command line rebuilt the way `Cmd_ForwardToServer` (hw.dll `0x101b62d0`) sends it:
    /// the name, a space, then the arguments (quoted when they hold a space) or, without any, a
    /// line feed. `cmd <text>` sends just the text.
    pub fn forward_text(&self) -> String {
        let args: Vec<String> = self.args.iter().map(|a| quoted(a)).collect();
        if self.name.eq_ignore_ascii_case("cmd") {
            if args.is_empty() {
                "\n".to_string()
            } else {
                args.join(" ")
            }
        } else if args.is_empty() {
            format!("{} \n", self.name)
        } else {
            format!("{} {}", self.name, args.join(" "))
        }
    }
}

/// Whether the original's engine sends this command of its own on to the server the client is
/// connected to (hw.dll `Host_Ping_f` `0x101ce9d0` and its like).
pub fn goes_to_server(tokens: &[String], local_game: bool) -> bool {
    let name = tokens.first().map(|t| t.to_ascii_lowercase());
    match name.as_deref() {
        Some("ping" | "pause" | "setpause" | "unpause" | "tell" | "showinfo" | "dropclient") => {
            true
        }
        // A local game's server runs these at its own console.
        Some("kick" | "stat") => !local_game,
        _ => false,
    }
}

/// What goes out for a command line the engine forwards to the server (`Cmd_ForwardToServer`):
/// one without arguments ends in a space and a line feed. A command of the client DLL goes out as
/// it is written (`pfnServerCmd`) and is not to be passed through this.
pub fn engine_forward(line: &str) -> Cow<'_, str> {
    if line.contains(|c: char| c.is_ascii_whitespace()) {
        Cow::Borrowed(line)
    } else {
        Cow::Owned(format!("{line} \n"))
    }
}

/// The commands the client knows by name and their flags.
#[derive(Debug, Clone)]
pub struct CommandRegistry {
    cmds: BTreeMap<String, u32>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandRegistry {
    /// The engine commands of `cl_main.c` that matter to the connection, with Xash's flags.
    /// Commands whose handler lives in the shell (`exec`, `bind`, `play`, ...) are added by the
    /// shell with [`register`](Self::register); until then they are forwarded to the server like
    /// any unknown command.
    pub fn new() -> Self {
        let mut r = Self {
            cmds: BTreeMap::new(),
        };
        for name in [
            "reconnect",
            "disconnect",
            "echo",
            "fullserverinfo",
            "cmd",
            "upload",
        ] {
            r.register(name, CMD_STUFFTEXT_OK);
        }
        // The commands the shell executes for a server (`classify_shell_command`): they must be
        // known here, or the connection would forward them to the server as unknown commands.
        for name in ["spk", "speak", "play", "mp3", "cd", "stopsound"] {
            r.register(name, CMD_STUFFTEXT_OK);
        }
        for name in cs_cvar::client_dll_commands() {
            r.register(&name, CMD_STUFFTEXT_OK);
        }
        // `Cmd_AddRestrictedCommand` in `CL_InitLocal` (slowhack defense).
        for name in [
            "setinfo",
            "userinfo",
            "connect",
            "retry",
            "quit",
            "exit",
            "rcon",
            "bind",
            "unbind",
            "unbindall",
            "exec",
            "alias",
            "motd_write",
            "writecfg",
            "writeid",
            "writeip",
            "_restart",
            "condump",
            "screenshot",
            "record",
            "killdemo",
            "localservers",
            "internetservers",
            "ui_queryserver",
            "waveplaylen",
            "replaybufferdat",
        ] {
            r.register(name, CMD_PRIVILEGED);
        }
        r
    }

    pub fn register(&mut self, name: &str, flags: u32) {
        self.cmds.insert(name.to_ascii_lowercase(), flags);
    }

    pub fn flags(&self, name: &str) -> Option<u32> {
        self.cmds.get(&name.to_ascii_lowercase()).copied()
    }

    /// The per-command half of retail's stufftext check (`Cmd_ExecuteString`, hw.dll
    /// `0x101b5e50`): a privileged command never runs for a server; while `cl_filterstuffcmd`
    /// is above zero a filterable command or one with a `cl_`/`gl_`/`m_`/`r_`/`hud_` prefix is
    /// refused too. Everything else runs (default-allow).
    pub fn stufftext_may_run(&self, name: &str, filter: bool) -> bool {
        let flags = self.flags(name).unwrap_or(0);
        if flags & CMD_PRIVILEGED != 0 {
            return false;
        }
        if !filter {
            return true;
        }
        if flags & CMD_FILTERABLE != 0 {
            return false;
        }
        !has_filtered_prefix(name)
    }
}

/// `stricmp`-style `strstr` (hw.dll `0x102051e0`): byte offset of the first case-insensitive
/// occurrence of `needle` in `hay`.
fn stristr(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// The first occurrence of `needle` starts a command: it is at the start of `text` or follows
/// one of `seps`.
fn at_word_start(text: &str, needle: &str, seps: &[u8]) -> bool {
    match stristr(text, needle) {
        Some(0) => true,
        Some(i) => seps.contains(&text.as_bytes()[i - 1]),
        None => false,
    }
}

/// `CL_ParseStuffText`'s filter, `sub_101AAA30` of hw.dll build 10210: whether the text a
/// server stuffed may be executed at all. `filter` is the value of `cl_filterstuffcmd`
/// (retail default `0`, `FCVAR_ARCHIVE | FCVAR_PRIVILEGED`).
///
/// Always refused: a command word (`argv[0]`) containing `bind`, `_set`, `unbind`, `retry`,
/// `quit`, `_restart`, `motd_write`, `motdfile`, `kill`, `exit`, `writecfg`, `cl_filterstuffcmd`
/// or `unbindall` or starting with `connect`; text starting with `alias `; a `connect `
/// that is not the tail of `reconnect` at the start of a command; `motd_write`, `motdfile`,
/// `retry`, `_set`, `quit`, `kill` at the start of a command; `bind `, `unbind `, `_restart`,
/// `exit`, `exec`, `writecfg`, `cl_filterstuffcmd`, `unbindall` anywhere. While `filter > 0`
/// also refused: `ex_interp `, `say `, `developer`, `timerefresh`, `rate`, `cd `, `fps_max`,
/// `speak_enabled`, `voice_enable`, `sensitivity`, `sys_ticrate`, `setinfo`, `removedemo`,
/// `volume`, `mp3volume` anywhere, `cl_`/`gl_`/`m_`/`r_`/`hud_` at the start of a command and
/// any control byte but `\n`. Like the original only the first occurrence of each word is
/// examined.
pub fn stufftext_allowed(text: &str, filter: f32) -> bool {
    const SEPS4: &[u8] = b" ;\n\r";
    const SEPS2: &[u8] = b" ;";
    let argv0 = split_lines(text)
        .first()
        .and_then(|l| tokenize(l))
        .map(|c| c.name)
        .unwrap_or_default();
    if stristr(&argv0, "connect") == Some(0) {
        return false;
    }
    for banned in [
        "bind",
        "_set",
        "unbind",
        "retry",
        "quit",
        "_restart",
        "motd_write",
        "motdfile",
        "kill",
        "exit",
        "writecfg",
        "cl_filterstuffcmd",
        "unbindall",
    ] {
        if stristr(&argv0, banned).is_some() {
            return false;
        }
    }
    if text.len() >= 6 && text.as_bytes()[..6].eq_ignore_ascii_case(b"alias ") {
        return false;
    }
    // `connect ` unless it is the tail of `reconnect`.
    let reconnect = stristr(text, "reconnect");
    let mut connect = stristr(text, "connect ");
    if let (Some(c), Some(r)) = (connect, reconnect)
        && r + 2 == c
    {
        connect = stristr(&text[c + 1..], "connect ").map(|i| i + c + 1);
    }
    if let Some(c) = connect
        && (c == 0 || SEPS4.contains(&text.as_bytes()[c - 1]))
    {
        return false;
    }
    for word in ["motd_write", "motdfile", "retry", "_set"] {
        if at_word_start(text, word, SEPS4) {
            return false;
        }
    }
    if ["bind ", "unbind "]
        .iter()
        .any(|w| stristr(text, w).is_some())
    {
        return false;
    }
    if at_word_start(text, "quit", SEPS4) {
        return false;
    }
    if stristr(text, "_restart").is_some() {
        return false;
    }
    if at_word_start(text, "kill", SEPS4) {
        return false;
    }
    for word in ["exit", "exec", "writecfg", "cl_filterstuffcmd", "unbindall"] {
        if stristr(text, word).is_some() {
            return false;
        }
    }
    if filter > 0.0 {
        for word in [
            "ex_interp ",
            "say ",
            "developer",
            "timerefresh",
            "rate",
            "cd ",
            "fps_max",
            "speak_enabled",
            "voice_enable",
            "sensitivity",
            "sys_ticrate",
            "setinfo",
            "removedemo",
            "volume",
            "mp3volume",
        ] {
            if stristr(text, word).is_some() {
                return false;
            }
        }
        for prefix in ["cl_", "gl_", "m_", "r_", "hud_"] {
            if at_word_start(text, prefix, SEPS2) {
                return false;
            }
        }
        // The original reads signed chars: every byte >= 0x80 counts as a control character.
        if text.bytes().any(|b| (b as i8) < 32 && b != b'\n') {
            return false;
        }
    }
    true
}

/// The text servers and recordings send (`Cbuf_AddFilteredText`, hw.dll `0x101b4c50`). It has a
/// command buffer of its own: `Cbuf_Execute` (`0x101b4cf0`) runs all of what the user typed and then
/// one command of this, so a `+attack` and the `-attack` behind it are a frame apart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilteredCommands {
    text: String,
}

impl FilteredCommands {
    /// The size of the buffer (`filteredcmd_text`, hw.dll `0x101b4e70`).
    const CAPACITY: usize = 0x4000;
    /// Longer commands are cut off.
    const LONGEST: usize = 1023;

    /// `false` when the text does not fit: then none of it is taken.
    pub fn add(&mut self, text: &str) -> bool {
        let fits = self.text.len() + text.len() < Self::CAPACITY;
        if fits {
            self.text.push_str(text);
        }
        fits
    }

    /// `Cbuf_InsertText`: the body of an alias goes before what waits already.
    pub fn insert(&mut self, text: &str) -> bool {
        let fits = self.text.len() + text.len() < Self::CAPACITY;
        if fits {
            self.text.insert_str(0, text);
        }
        fits
    }

    /// Takes the next command (hw.dll `0x101b4d10`): up to a line feed, or a `;` outside quotes.
    /// An empty one counts as well.
    pub fn next_command(&mut self) -> Option<String> {
        if self.text.is_empty() {
            return None;
        }
        let mut quoted = false;
        let end = self.text.bytes().position(|b| {
            quoted ^= b == b'"';
            b == b'\n' || (b == b';' && !quoted)
        });
        let mut command = match end {
            Some(end) => {
                let rest = self.text.split_off(end + 1);
                std::mem::replace(&mut self.text, rest)
            }
            None => std::mem::take(&mut self.text),
        };
        if let Some(end) = end {
            command.truncate(end);
        }
        command.truncate(command.floor_char_boundary(Self::LONGEST));
        Some(command)
    }
}

/// Splits stuffed text into command lines the way `Cbuf_ExecuteCommandsFromBuffer` does: a line
/// ends at a newline, a carriage return or a `;` outside quotes; `\"` and `\\` inside quotes do
/// not end the quote; a `//` that follows whitespace starts a comment to the end of the line.
/// Empty lines are dropped; a line of `MAX_CMD_LINE` bytes or more is dropped with its tail
/// (the original prints an overflow error and skips it).
pub fn split_lines(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let mut quotes = false;
        let mut comment: Option<usize> = None;
        while i < bytes.len() {
            if comment.is_none() {
                if bytes[i] == b'"' {
                    quotes = !quotes;
                }
                if quotes {
                    if i + 1 < bytes.len()
                        && bytes[i] == b'\\'
                        && (bytes[i + 1] == b'"' || bytes[i + 1] == b'\\')
                    {
                        i += 1;
                    }
                } else {
                    if bytes[i] == b'/'
                        && bytes.get(i + 1) == Some(&b'/')
                        && (i == start || bytes[i - 1] <= b' ')
                    {
                        comment = Some(i);
                    }
                    if bytes[i] == b';' {
                        break;
                    }
                }
            }
            if bytes[i] == b'\n' || bytes[i] == b'\r' {
                break;
            }
            i += 1;
        }
        let end = comment.unwrap_or(i.min(bytes.len()));
        let line = &text[start..end];
        // Step over the separator.
        i += 1;
        if line.len() >= MAX_CMD_LINE - 1 {
            continue;
        }
        if !line.trim().is_empty() {
            lines.push(line.to_string());
        }
    }
    lines
}

/// `Cmd_TokenizeString`: whitespace separated tokens, a quoted token may hold spaces.
/// An empty line gives `None`.
pub fn tokenize(line: &str) -> Option<ConsoleCommand> {
    let mut tokens: Vec<String> = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut token = String::new();
        if c == '"' {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' if matches!(chars.peek(), Some('"' | '\\')) => {
                        token.push(chars.next().unwrap_or('\\'));
                    }
                    c => token.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                token.push(c);
                chars.next();
            }
        }
        tokens.push(token);
    }
    if tokens.is_empty() {
        return None;
    }
    let name = tokens.remove(0);
    Some(ConsoleCommand { name, args: tokens })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_split_on_semicolons_newlines_and_respect_quotes() {
        assert_eq!(
            split_lines("a 1; b \"x;y\"\nc // note\n\n  \r d"),
            vec!["a 1", " b \"x;y\"", "c ", " d"]
        );
        assert_eq!(split_lines("echo \"a\\\"b;c\""), vec!["echo \"a\\\"b;c\""]);
        // `//` inside a word is not a comment.
        assert_eq!(split_lines("exec http://x"), vec!["exec http://x"]);
    }

    /// hw.dll `0x101b4d10` with the limit of one command.
    #[test]
    fn sent_text_gives_one_command_at_a_time() {
        let mut sent = FilteredCommands::default();
        assert_eq!(sent.next_command(), None);
        assert!(sent.add("+attack\n-attack\n"));
        assert_eq!(sent.next_command().as_deref(), Some("+attack"));
        // The body of an alias comes before the rest; a `;` in quotes parts nothing.
        assert!(sent.insert("echo \"a;b\"; spk c\n"));
        assert_eq!(sent.next_command().as_deref(), Some("echo \"a;b\""));
        assert_eq!(sent.next_command().as_deref(), Some(" spk c"));
        assert_eq!(sent.next_command().as_deref(), Some("-attack"));
        assert_eq!(sent.next_command(), None);
        // Text without an end goes on with the next one; an empty line takes its turn.
        assert!(sent.add("ec") && sent.add("ho x\n\ny"));
        let all: Vec<String> = std::iter::from_fn(|| sent.next_command()).collect();
        assert_eq!(all, ["echo x", "", "y"]);
        // What does not fit is left out whole, a long command is cut off.
        assert!(sent.add(&"é".repeat(0x1fff)));
        assert!(!sent.add("ab") && !sent.insert("ab") && sent.add("a"));
        assert_eq!(sent.next_command().map(|c| c.len()), Some(1022));
        assert_eq!(sent.next_command(), None);
    }

    #[test]
    fn tokens_and_forwarding() {
        let c = tokenize("say \"hello there\" 3").unwrap();
        assert_eq!(c.name, "say");
        assert_eq!(c.args, vec!["hello there", "3"]);
        assert_eq!(c.forward_text(), "say \"hello there\" 3");
        assert_eq!(tokenize("cmd say hi").unwrap().forward_text(), "say hi");
        // Without arguments: a space and a line feed (retail: `unpause `, `drop `).
        assert_eq!(tokenize("drop").unwrap().forward_text(), "drop \n");
        assert_eq!(tokenize("cmd").unwrap().forward_text(), "\n");
        assert_eq!(engine_forward("kill"), "kill \n");
        assert_eq!(engine_forward("jointeam 2"), "jointeam 2");
        assert_eq!(engine_forward("buy\n"), "buy\n");
        let goes = |line: &str, local| {
            let tokens: Vec<String> = line.split(' ').map(String::from).collect();
            goes_to_server(&tokens, local)
        };
        for name in [
            "ping",
            "Pause",
            "setpause",
            "unpause",
            "tell",
            "showinfo",
            "dropclient",
        ] {
            assert!(goes(name, true) && goes(name, false), "{name}");
        }
        assert!(goes("kick x", false) && !goes("kick x", true));
        assert!(goes("stat", false) && !goes("stat", true));
        let typed: Vec<String> = ["tell", "John Smith", "", "hi"].map(String::from).to_vec();
        assert_eq!(join_command(&typed), "tell \"John Smith\" \"\" hi");
        assert!(!goes("say hi", false) && !goes("users", false));
        assert_eq!(tokenize("  ").map(|c| c.name), None);
    }

    #[test]
    fn stufftext_command_check_is_default_allow_except_privileged_and_filtered() {
        let mut r = CommandRegistry::new();
        assert!(r.stufftext_may_run("reconnect", true));
        // An unflagged shell command is allowed (retail is default-allow).
        r.register("spk", 0);
        assert!(r.stufftext_may_run("spk", false));
        assert!(r.stufftext_may_run("totally_unknown", false));
        assert!(!r.stufftext_may_run("quit", true));
        assert!(!r.stufftext_may_run("quit", false));
        assert!(!r.stufftext_may_run("setinfo", false));
        r.register("cl_something", CMD_STUFFTEXT_OK);
        assert!(!r.stufftext_may_run("cl_something", true));
        assert!(r.stufftext_may_run("cl_something", false));
    }

    #[test]
    fn gap_106_text_filter_matches_hw_dll_sub_101aaa30() {
        // The retail default (`cl_filterstuffcmd 0`) lets these through.
        for ok in [
            "spk \"vox/x\"",
            "speak fvox/y",
            "chooseteam",
            "menuselect 1; slot10",
            "echo hi; cl_lw 0; name x",
            "reconnect",
            "say hello",
            "rate 25000",
            "setinfo _vgui_menus 1",
            "echo \"a;b\"; spk x",
            "echo requit",
            "mp3 play x.mp3",
        ] {
            assert!(stufftext_allowed(ok, 0.0), "{ok}");
        }
        for bad in [
            "quit",
            "echo x; quit",
            "echo x\nquit",
            "Alias a b",
            "alias a b",
            "bind k +jump",
            "echo unbind k",
            "unbindall",
            "exec x.cfg",
            "echo exec",
            "writecfg",
            "motd_write 1",
            "retry",
            "connect 1.2.3.4",
            "echo 1; connect 1.2.3.4",
            "kill",
            "echo exit",
            "_restart",
            "cl_filterstuffcmd 1",
            "_setfoo",
            "echo hi; _set x",
            "reconnect; connect 1.2.3.4",
        ] {
            assert!(!stufftext_allowed(bad, 0.0), "{bad}");
        }
        // `reconnect ` alone is not a `connect ` command, and only a word start counts.
        assert!(stufftext_allowed("echo a; reconnect", 0.0));
        assert!(stufftext_allowed("echo disconnect now", 0.0));
        assert!(stufftext_allowed("echo mykill", 0.0));
        // With the filter on, the extra words, prefixes and control bytes go too.
        for bad in [
            "cl_lw 0",
            "echo x; gl_ztrick 1",
            "m_pitch 1",
            "r_decals 1",
            "hud_draw 0",
            "say hi",
            "rate 1",
            "setinfo a b",
            "fps_max 10",
            "volume 1",
            "echo \u{1}",
            "echo é",
            "cd play 1",
        ] {
            assert!(!stufftext_allowed(bad, 1.0), "{bad}");
            if !bad.starts_with("echo \u{1}") && bad != "echo é" {
                assert!(stufftext_allowed(bad, 0.0), "{bad}");
            }
        }
        assert!(stufftext_allowed("echo hello; spk x", 1.0));
        assert!(stufftext_allowed("echo_cl_not_a_prefix", 1.0));
    }
}
