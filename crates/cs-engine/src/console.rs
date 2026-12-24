//! The server console: the commands an operator types at the dedicated server (or an RCON-like
//! transport later) and what they do. [`Server::console_command`] is the single entry point; it
//! never panics, whatever the line holds.
//!
//! Dispatch order for the first token (matched case-insensitively, an assumption about HLDS):
//! 1. the engine commands `status`, `kick`, `say`, `changelevel`, `map`, `quit`, `exit`;
//! 2. an `alias`;
//! 3. a registered cvar of that name (shows or sets it);
//! 4. [`GameDll::server_command`];
//! 5. otherwise nothing: the original says nothing of a command it does not know.
//!
//! Text that clients control (their names) or that the operator typed is echoed with every
//! control character (U+0000 to U+001F and U+007F) replaced by `?`, so a client name cannot
//! inject terminal escape sequences into the operator's console.

use cs_proto48::handshake::tokenize_goldsrc_line;

use crate::api_messages::MsgDest;
use crate::client::ClientState;
use crate::game::GameDll;
use crate::server::Server;

/// Longest console line processed, in bytes; the rest of a longer line is ignored.
pub const MAX_CONSOLE_LINE: usize = 1024;
/// Longest map name `changelevel` and `map` accept, in characters.
const MAX_MAP_NAME: usize = 64;
/// An alias has a shorter name than this.
const MAX_ALIAS_NAME: usize = 32;
/// `PatchVersion` of the game's `steam.inf`.
const PATCH_VERSION: &str = "1.1.2.7";
/// Reason a client is told when `kick` is given none (`swds.dll` `Host_Kick_f` `0x1020333f`).
const DEFAULT_KICK_REASON: &str = "Kicked";
/// Built-in server console commands listed by `cmdlist`.
const SERVER_CONSOLE_COMMANDS: &[&str] = &[
    "addip",
    "alias",
    "banid",
    "changelevel",
    "changelevel2",
    "cmdlist",
    "cvarlist",
    "dropclient",
    "echo",
    "exec",
    "exit",
    "fullinfo",
    "heartbeat",
    "hpkextract",
    "hpklist",
    "hpkremove",
    "hpkval",
    "kick",
    "listid",
    "listip",
    "localinfo",
    "log",
    "logaddress",
    "logaddress_add",
    "logaddress_del",
    "logaddress_delall",
    "map",
    "maps",
    "pause",
    "ping",
    "quit",
    "removeid",
    "reload",
    "removeip",
    "resetrcon",
    "restart",
    "say",
    "serverinfo",
    "setmaster",
    "setpause",
    "showinfo",
    "stat",
    "stats",
    "status",
    "tell",
    "unpause",
    "user",
    "users",
    "version",
    "wait",
    "writeid",
    "writeip",
];

/// What a console command asks of its caller.
#[derive(Debug, PartialEq)]
pub enum ConsoleOutcome {
    /// Text to print on the console, possibly empty; errors are reported this way too.
    Output(String),
    /// Switch to the named map. The name is validated (`[A-Za-z0-9_-]`, 1 to 64 characters)
    /// but the engine does not check that the map exists; the caller loads it and then calls
    /// [`Server::change_map`].
    ChangeLevel(String),
    /// Shut the server down.
    Quit,
}

/// Replaces control characters (U+0000 to U+001F, U+007F) with `?`.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c < ' ' || c == '\u{7F}' { '?' } else { c })
        .collect()
}

/// Like [`clean`] but keeps newlines, for text that is meant to span lines.
fn clean_multiline(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c != '\n' && (c < ' ' || c == '\u{7F}') {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// `line` up to its first NUL and at most [`MAX_CONSOLE_LINE`] bytes, cut on a character
/// boundary.
fn clip_line(line: &str) -> &str {
    let line = line.split('\0').next().unwrap_or("");
    let mut end = line.len().min(MAX_CONSOLE_LINE);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

fn output(text: impl Into<String>) -> ConsoleOutcome {
    ConsoleOutcome::Output(text.into())
}

/// Whether `name` is a map name `changelevel`, `map` and [`EngineApi::change_level`] accept:
/// 1 to 64 characters, each a letter, digit, `_` or `-`.
///
/// [`EngineApi::change_level`]: crate::EngineApi::change_level
pub fn valid_map_name(name: &str) -> bool {
    (1..=MAX_MAP_NAME).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Splits a GoldSrc console buffer into individual commands (`Cbuf_Execute`):
/// - `;`, `\n`, and `\r` outside `"..."` quotes separate commands;
/// - `//` outside `"..."` quotes comments out the remainder of the current line;
/// - `;` and `//` inside `"..."` quotes are kept verbatim as part of the argument.
pub(crate) fn split_console_commands(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut cmds = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut in_quotes = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                let seg = line[start..i].trim();
                if !seg.is_empty() {
                    cmds.push(seg.to_string());
                }
                // Skip to the next newline (or end of input).
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                while i < bytes.len() && (bytes[i] == b'\n' || bytes[i] == b'\r') {
                    i += 1;
                }
                start = i;
                continue;
            }
            if matches!(b, b';' | b'\n' | b'\r') {
                let seg = line[start..i].trim();
                if !seg.is_empty() {
                    cmds.push(seg.to_string());
                }
                i += 1;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    if start < line.len() {
        let seg = line[start..].trim();
        if !seg.is_empty() {
            cmds.push(seg.to_string());
        }
    }
    cmds
}

/// Validates and normalizes `bannedcfgfile` / `listipcfgfile` (`swds.dll` `SV_WriteID_f`
/// `0x1020e643..0x1020e71c`): forbids path traversal, defaults extension to `.cfg`, and
/// refuses non-`.cfg` extensions.
fn resolve_ban_cfg_filename(raw: &str) -> Result<String, String> {
    let mut name = raw.trim().to_string();
    if name.is_empty() {
        return Err("Couldn't open banned config file, no file name specified.\n".to_string());
    }
    if name.starts_with('/') || name.contains(':') || name.contains("..") || name.contains('\\') {
        return Err(format!(
            "Couldn't open {name} (contains illegal characters).\n"
        ));
    }
    if !name.contains('.') {
        name.push_str(".cfg");
    }
    let has_cfg_ext = name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("cfg"));
    if !has_cfg_ext {
        return Err(format!(
            "Couldn't open {name} (wrong file extension, must be .cfg).\n"
        ));
    }
    Ok(name)
}

/// The length of a ban as `banid` and `addip` read it: below 0.01 minutes is for good.
fn ban_minutes(typed: &str) -> f64 {
    let minutes = f64::from(cs_cvar::q_atof(typed));
    if minutes.is_finite() && minutes >= 0.01 {
        minutes
    } else {
        0.0
    }
}

/// What `addip` and `removeip` say of an address they cannot read (hw.dll `0x10210a60`).
fn bad_filter(pattern: &str) -> String {
    format!("Bad filter address: {}\n", clean(pattern))
}

fn not_connected(name: &str) -> ConsoleOutcome {
    output(format!("Can't \"{}\", not connected\n", clean(name)))
}

fn change_to(map: &str) -> ConsoleOutcome {
    if valid_map_name(map) {
        ConsoleOutcome::ChangeLevel(map.to_string())
    } else {
        output("Invalid map name: use 1 to 64 letters, digits, '_' or '-'\n")
    }
}

fn address_text(peer: &cs_transport::PeerAddr) -> String {
    match peer {
        cs_transport::PeerAddr::Udp(addr) => addr.to_string(),
        _ => "loopback".to_string(),
    }
}

/// What follows the first token of a command line (`Cmd_Args`), quotes and all.
pub(crate) fn raw_args(line: &str) -> &str {
    let line = line.trim_start();
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map_or("", |(_, rest)| rest),
        None => line
            .split_once(|c: char| c.is_ascii_whitespace())
            .map_or("", |(_, rest)| rest),
    };
    rest.trim_start()
}

/// At most `max` bytes of `text`, cut on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `Info_Print` (hw.dll `0x101d4e50`): each key padded to 20 bytes, then its value.
fn info_print<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut out = String::new();
    for (key, value) in pairs {
        let key = clean(key);
        let pad = " ".repeat(20usize.saturating_sub(key.len()));
        out.push_str(&format!("{key}{pad}{}\n", clean(value)));
    }
    out
}

/// A row of `stat`: `%-2.2s\t%-9.9s\t%-7.7s\t%-20.20s\t%-4.4s\t%-8.8s\t%-4.4s\t%-4.4s\t%-21.21s`.
fn stat_row(columns: [&str; 9]) -> String {
    let widths = [2, 9, 7, 20, 4, 8, 4, 4, 21];
    let columns: Vec<String> = columns
        .iter()
        .zip(widths)
        .map(|(text, width)| {
            let text = cut(text, width);
            format!("{text}{}", " ".repeat(width - text.len()))
        })
        .collect();
    columns.join("\t") + "\n"
}

/// What a row of `status` says about one client.
struct StatusRow<'a> {
    /// Its slot, counted from 1.
    number: usize,
    name: &'a str,
    userid: i32,
    id: &'a str,
    /// Spectators, slots and delay of an HLTV proxy.
    proxy: Option<(i32, i32, i32)>,
    frags: i32,
    seconds: u64,
    ping: u16,
    loss: u8,
    address: Option<std::net::SocketAddr>,
}

/// `#%2i %8s %i %s`, then ` %3i` frags (a proxy: ` hltv:%u/%u delay:%u`), the time connected,
/// ` %4i  %3i` ping and loss (not for a proxy) and the address.
fn status_row(client: &StatusRow<'_>) -> String {
    let name = format!("\"{}\"", client.name);
    // `%8s` pads by bytes.
    let pad = " ".repeat(8usize.saturating_sub(name.len()));
    let mut row = format!(
        "#{:>2} {pad}{name} {} {}",
        client.number, client.userid, client.id
    );
    match client.proxy {
        Some((spectators, slots, delay)) => {
            row.push_str(&format!(" hltv:{spectators}/{slots} delay:{delay}"));
        }
        None => row.push_str(&format!(" {:>3}", client.frags)),
    }
    let (h, m, s) = (
        client.seconds / 3600,
        (client.seconds / 60) % 60,
        client.seconds % 60,
    );
    if h > 0 {
        row.push_str(&format!(" {h:>2}:{m:02}:{s:02}"));
    } else {
        row.push_str(&format!(" {m:02}:{s:02}"));
    }
    if client.proxy.is_none() {
        row.push_str(&format!(" {:>4}  {:>3}", client.ping, client.loss));
    }
    if let Some(address) = client.address {
        row.push_str(&format!(" {address}"));
    }
    row.push('\n');
    row
}

impl<G: GameDll> Server<G> {
    /// Runs one console line and says what to do next.
    ///
    /// The line is cut at its first NUL byte and to [`MAX_CONSOLE_LINE`] bytes, then tokenized
    /// like a GoldSrc command line (quotes group). An empty or blank line gives `Output("")`.
    /// Invalid input (missing or extra arguments, unknown targets, bad map names) never changes
    /// anything and gives an `Output` that says why. See the module documentation for the
    /// dispatch order and the character cleaning of echoed text.
    ///
    /// Commands:
    /// - `status [log]`: the original's table, see `status_lines`; `log` also writes it to
    ///   `status.log`.
    /// - `kick <name> | # <userid> [reason]`: see `kick_command`; `say <text>`: chat under the
    ///   host's name. The other commands answer as their `Host_*` and `SV_*` functions do.
    /// - `changelevel <map>` and `map <map>`: [`ConsoleOutcome::ChangeLevel`].
    /// - `quit`, `exit`: [`ConsoleOutcome::Quit`].
    /// - `<cvar>` shows a cvar, `<cvar> <value>` sets it (further arguments are ignored).
    ///   The registry has no read-only flag, so every registered cvar can be set. Setting an
    ///   movement cvar changes what clients that sign on later are sent in `svc_newmovevars`;
    ///   clients already in the game are sent it again with their next command
    ///   (`SV_RunCmd` checks per command, as ReHLDS does).
    pub fn console_command(&mut self, line: &str) -> ConsoleOutcome {
        let clipped = clip_line(line);
        let parts = split_console_commands(clipped);
        if parts.is_empty() {
            return output("");
        }
        let mut combined = String::new();
        for part in parts {
            match self.console_command_single(&part) {
                ConsoleOutcome::Output(text) => combined.push_str(&text),
                outcome @ (ConsoleOutcome::ChangeLevel(_) | ConsoleOutcome::Quit) => {
                    return outcome;
                }
            }
        }
        output(combined)
    }

    fn console_command_single(&mut self, line: &str) -> ConsoleOutcome {
        let argv = tokenize_goldsrc_line(line);
        let Some(name) = argv.first() else {
            return output("");
        };
        if name.is_empty() {
            return output("");
        }
        match name.to_ascii_lowercase().as_str() {
            "status" => return self.console_status(&argv[1..]),
            "users" => return self.console_users(),
            "kick" => return output(self.kick_command(&argv[1..], raw_args(line), None)),
            // Typed at the console these go on to a server (`Cmd_ForwardToServer`), which a
            // dedicated one has not got: they work only for a client.
            "ping" | "pause" | "tell" | "showinfo" | "dropclient" | "god" | "notarget" | "fly"
            | "noclip" => return not_connected(name),
            "maxplayers" => return self.console_maxplayers(&argv[1..]),
            "setpause" | "unpause" | "wait" => return output(""),
            "alias" => return self.console_alias(&argv[1..]),
            "banid" => return self.console_banid(&argv[1..]),
            "removeid" => return self.console_removeid(&argv[1..]),
            "listid" => return output(self.bans.list_id(self.real_time)),
            "writeid" => return self.console_writeid(),
            "addip" => return self.console_addip(&argv[1..]),
            "removeip" => return self.console_removeip(&argv[1..]),
            "listip" => return output(self.bans.list_ip(self.real_time)),
            "writeip" => return self.console_writeip(),
            "log" => return self.console_log(&argv[1..]),
            "logaddress" => return self.console_logaddress(&argv[1..]),
            "logaddress_add" => return self.console_logaddress_add(&argv[1..]),
            "logaddress_del" => return self.console_logaddress_del(&argv[1..]),
            "logaddress_delall" => {
                self.logger.clear_addresses();
                return output("Cleared all log addresses\n");
            }
            "resetrcon" => {
                self.rcon.reset();
                return output("RCON failure counters and IP bans reset.\n");
            }
            "version" => return self.console_version(),
            "maps" => return self.console_maps(&argv[1..]),
            "stats" => return self.console_stats(),
            "stat" => return self.console_stat(&argv[1..]),
            "user" => return self.console_user(&argv[1..]),
            "serverinfo" => return self.console_serverinfo(&argv[1..]),
            "localinfo" => return self.console_localinfo(&argv[1..]),
            "fullinfo" if argv.len() == 2 => return not_connected(name),
            "fullinfo" => return output("fullinfo <complete info string>\n"),
            "setmaster" => return self.console_setmaster(&argv[1..]),
            "say" => return self.console_say(raw_args(line)),
            // The engine's `heartbeat` does nothing.
            "heartbeat" => return output(""),
            "echo" => return self.console_echo(&argv[1..]),
            "cvarlist" => return self.console_cvarlist(&argv[1..]),
            "cmdlist" => return self.console_cmdlist(&argv[1..]),
            "restart" | "reload" => return self.console_restart(),
            "hpklist" => return self.console_hpklist(&argv[1..]),
            "hpkextract" => return self.console_hpkextract(&argv[1..]),
            "hpkremove" => return self.console_hpkremove(&argv[1..]),
            "hpkval" => return self.console_hpkval(&argv[1..]),
            "map" => return self.console_map(&argv[1..], raw_args(line)),
            "changelevel" | "changelevel2" => return self.console_changelevel(&argv[1..]),
            "exec" => return self.console_exec(&argv[1..]),
            "quit" | "exit" => return ConsoleOutcome::Quit,
            _ => {}
        }
        if let Some(at) = self.alias_at(name) {
            return self.run_alias(at);
        }
        if let Some(cvar) = self.cvars.get(name) {
            let cvar_name = cvar.name.clone();
            return match argv.get(1) {
                None => output(format!(
                    "\"{}\" is \"{}\"\n",
                    clean(&cvar_name),
                    clean(&cvar.value)
                )),
                Some(value) => {
                    self.cvars.set(&cvar_name, value.clone());
                    if cvar_name.eq_ignore_ascii_case("mp_logfile") {
                        self.logger
                            .set_file_enabled(self.cvars.get_f32("mp_logfile") != 0.0);
                    }
                    output("")
                }
            };
        }
        if let Some(text) = self.with_game(|game, eng| game.server_command(eng, &argv)) {
            return output(clean_multiline(&text));
        }
        output("")
    }

    /// `Host_MaxPlayers_f`: the number of slots is settled when the server starts.
    fn console_maxplayers(&self, args: &[String]) -> ConsoleOutcome {
        output(if args.len() == 1 {
            "maxplayers cannot be changed while a server is running.\n".to_string()
        } else {
            format!("\"maxplayers\" is \"{}\"\n", self.clients.len())
        })
    }

    fn alias_at(&self, name: &str) -> Option<usize> {
        self.aliases
            .iter()
            .position(|(alias, _)| alias.eq_ignore_ascii_case(name))
    }

    /// `Cmd_Alias_f` (hw.dll `0x101b52b0`).
    fn console_alias(&mut self, args: &[String]) -> ConsoleOutcome {
        let Some((name, words)) = args.split_first() else {
            let list = self.aliases.iter();
            let lines = list.map(|(name, text)| {
                let text = clean_multiline(text);
                format!("{} : {text}\n", clean(name))
            });
            return output(format!(
                "Current alias commands:\n{}",
                lines.collect::<String>()
            ));
        };
        if name.len() >= MAX_ALIAS_NAME {
            return output("Alias name is too long\n");
        }
        let taken = ["_special", "special"];
        if self.cvars.get(name).is_some() || taken.iter().any(|t| name.eq_ignore_ascii_case(t)) {
            return output("Alias name is invalid\n");
        }
        let text: String = words.iter().map(|word| format!("{word} ")).collect();
        let text = text + "\n";
        match self.alias_at(name) {
            Some(at) => self.aliases[at].1 = text,
            None => self.aliases.insert(0, (name.clone(), text)),
        }
        output("")
    }

    /// Runs the text of an alias. One that calls itself ends at the depth of nested `exec` calls.
    fn run_alias(&mut self, at: usize) -> ConsoleOutcome {
        if self.exec_depth >= crate::cfgexec::MAX_EXEC_DEPTH {
            return output("");
        }
        let text = self.aliases[at].1.clone();
        self.exec_depth += 1;
        let outcome = self.console_command(&text);
        self.exec_depth -= 1;
        outcome
    }

    /// `Host_Status_f` (hw.dll `0x101cff00`), one entry for each line it prints. `console` is
    /// false when a client asked: it is shown no player's address (a proxy's excepted).
    fn status_lines(&self, console: bool) -> Vec<String> {
        let players = self.clients.iter().filter(|c| !c.is_free()).count();
        let address = self
            .net_address
            .map_or_else(|| "loopback".to_string(), |a| a.to_string());
        let mut lines = vec![
            format!("hostname:  {}\n", clean(&self.hostname())),
            // Not secured by VAC, so neither a secure-mode nor a Steam id text before the
            // application id.
            format!(
                "version :  48/{PATCH_VERSION} {} insecure  (10)\n",
                self.cfg.build
            ),
            format!("tcp/ip  :  {address}\n"),
            // Where the listener stands; a dedicated server has none.
            format!("map     :  {} at: 0 x, 0 y, 0 z\n", clean(&self.map.name)),
            format!(
                "players :  {players} active ({} max)\n",
                self.cfg.max_clients
            ),
            "\n".to_string(),
            "#      name userid uniqueid frag time ping loss adr\n".to_string(),
        ];
        for (index, client) in self.clients.iter().enumerate() {
            if client.state != ClientState::Active {
                continue;
            }
            let slot = index as u8;
            let userinfo = &self.views[index].userinfo;
            let name = clean(userinfo.get("name").unwrap_or(""));
            let proxy = self.is_proxy(slot).then(|| {
                let key = |k| cs_cvar::parser::atoi(userinfo.get(k).unwrap_or(""));
                (key("hspecs"), key("hslots"), key("hdelay"))
            });
            let id = if client.fake {
                crate::bans::BOT_AUTH_ID.to_string()
            } else if proxy.is_some() {
                "HLTV".to_string()
            } else {
                clean(&client.auth_id)
            };
            let address = match client.addr {
                Some(cs_transport::PeerAddr::Udp(a)) if console || proxy.is_some() => Some(a),
                _ => None,
            };
            lines.push(status_row(&StatusRow {
                number: index + 1,
                name: &name,
                userid: client.userid,
                id: &id,
                proxy,
                frags: self.game.client_frags(slot),
                seconds: (self.real_time - client.connected_at).max(0.0) as u64,
                ping: client.pings.ping_ms(),
                loss: client.loss_percent(),
                address,
            }));
        }
        lines.push(format!("{players} users\n"));
        lines
    }

    /// `status log` also leaves what was printed in `status.log` of the game directory.
    fn write_status_log(&self, args: &[String], lines: &[String]) {
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(args, [a] if a.eq_ignore_ascii_case("log"))
            && let Some(dir) = self.customizations.hpk_dir()
        {
            let _ = std::fs::write(dir.join("status.log"), lines.concat());
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (args, lines);
    }

    fn console_status(&self, args: &[String]) -> ConsoleOutcome {
        let lines = self.status_lines(true);
        self.write_status_log(args, &lines);
        output(lines.concat())
    }

    /// A client's own `status`: the same table, printed to it.
    pub(crate) fn client_status(&mut self, slot: u8, args: &[String]) {
        let lines = self.status_lines(false);
        self.write_status_log(args, &lines);
        for line in lines {
            self.client_printf(slot, &line);
        }
    }

    /// `SV_ClientPrintf`: one `svc_print` to the client of `slot`.
    pub(crate) fn client_printf(&mut self, slot: u8, text: &str) {
        let client = &mut self.clients[usize::from(slot)];
        if client.fake {
            return;
        }
        let mut w = cs_proto48::bitbuf::MsgWriter::new();
        cs_proto48::messages::write_svc_print(&mut w, text);
        client.chan.write_reliable(w.as_slice());
    }

    /// `Host_Kick_f` (hw.dll `0x102049e0`), typed at the console (`asker` is `None`) or sent by
    /// the client in slot `asker`. `raw` is what was typed after `kick`. Returns what the
    /// server's console prints.
    pub(crate) fn kick_command(
        &mut self,
        args: &[String],
        raw: &str,
        asker: Option<usize>,
    ) -> String {
        if args.is_empty() {
            return "usage:  kick < name > | < # userid >\n".to_string();
        }
        let loopback = |server: &Self, slot: usize| {
            matches!(
                server.clients[slot].addr,
                Some(cs_transport::PeerAddr::Loopback(_))
            )
        };
        if let Some(slot) = asker
            && !loopback(self, slot)
        {
            self.client_printf(
                slot as u8,
                "You can't 'kick' because you are not a server operator\n",
            );
            return String::new();
        }
        let connected = self
            .clients
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_free());
        // How many of the arguments name the player.
        let (found, named) = if let Some(rest) = args[0].strip_prefix('#') {
            let (wanted, named) = match args.get(1) {
                Some(next) if rest.is_empty() => (next.as_str(), 2),
                _ => (rest, 1),
            };
            let userid = cs_cvar::parser::atoi(wanted);
            let found = connected
                .filter(|(_, c)| {
                    (userid != 0 && c.userid == userid)
                        || (!wanted.is_empty() && c.auth_id.eq_ignore_ascii_case(wanted))
                })
                .map(|(i, _)| i)
                .next();
            (found, named)
        } else {
            let found = connected
                .filter(|(i, _)| {
                    let name = self.views[*i].userinfo.get("name").unwrap_or("");
                    name.eq_ignore_ascii_case(&args[0])
                })
                .map(|(i, _)| i)
                .next();
            (found, 1)
        };
        // Nobody of that name or number: nothing is said.
        let Some(index) = found else {
            return String::new();
        };
        if self.listen_server && loopback(self, index) {
            return "The local player cannot be kicked!\n".to_string();
        }
        let name_of = |server: &Self, slot: usize| {
            clean(server.views[slot].userinfo.get("name").unwrap_or(""))
        };
        // At a listen server's console it is the host who kicks, by name.
        let host = asker.or_else(|| {
            self.listen_server
                .then(|| (0..self.clients.len()).find(|&i| loopback(self, i)))
                .flatten()
        });
        let by = host.map_or_else(|| "Console".to_string(), |slot| name_of(self, slot));
        // The reason is cut out of the line by the lengths of the arguments before it.
        let offset: usize = args[..named].iter().map(|a| a.len() + 1).sum();
        let reason = (args.len() > named)
            .then(|| raw.get(offset..))
            .flatten()
            .map(clean);
        let name = name_of(self, index);
        let userid = self.clients[index].userid;
        let auth_id = self.clients[index].auth_id.clone();
        let (print, wire, message) = match &reason {
            Some(reason) => (
                format!("Kicked by {by}: {reason}\n"),
                format!("Kicked :{reason}"),
                format!(" (message \"{reason}\")"),
            ),
            None => (
                format!("Kicked by {by}\n"),
                DEFAULT_KICK_REASON.to_string(),
                String::new(),
            ),
        };
        self.client_printf(index as u8, &print);
        self.logger.log(
            self.real_time,
            &format!("Kick: \"{name}<{userid}><{auth_id}><>\" was kicked by \"{by}\"{message}"),
        );
        self.kick(index as u8, &wire);
        String::new()
    }

    /// `Host_Say` typed at the console (hw.dll `0x101cf1b0`): `<hostname> text` goes to
    /// everybody as chat.
    fn console_say(&mut self, raw: &str) -> ConsoleOutcome {
        if raw.is_empty() {
            return output("");
        }
        // A quote in front takes the last character with it.
        let said = match raw.strip_prefix('"') {
            Some(rest) => {
                let mut chars = rest.chars();
                chars.next_back();
                chars.as_str()
            }
            None => raw,
        };
        // Byte 1 makes it the player colour.
        let prefix = format!("\u{1}<{}> ", clean(&self.hostname()));
        let said = clean(cut(said, 126usize.saturating_sub(prefix.len()).min(63)));
        let line = format!("{prefix}{said}\n");
        self.logger
            .log(self.real_time, &format!("Server say \"{said}\""));
        let slots: Vec<u8> = (0..self.clients.len())
            .filter(|&i| self.clients[i].state == ClientState::Active && !self.clients[i].fake)
            .map(|i| i as u8)
            .collect();
        self.say_to(slots, &line);
        output("")
    }

    /// Sends `line` as chat from nobody to the clients of `slots`.
    fn say_to(&mut self, slots: Vec<u8>, line: &str) {
        let message = cs_proto48::usermsg::CsUserMsg::SayText {
            sender_id: 0,
            text: line.to_string(),
            params: Vec::new(),
        };
        self.with_game(|_, eng| {
            for slot in slots {
                // A game without the message still has a console to print in.
                if !eng.send_usermsg(MsgDest::One(slot), &message) {
                    eng.client_print(slot, line);
                }
            }
        });
    }

    /// `Host_Tell_f` (hw.dll `0x101d0410`) from the client in `slot`: a line of chat for the
    /// first player of a name. `raw` is what was typed after `tell`.
    pub(crate) fn client_tell(&mut self, slot: u8, raw: &str, args: &[String]) {
        let [to, _, ..] = args else {
            return;
        };
        let name_of = |server: &Self, slot: usize| {
            clean(server.views[slot].userinfo.get("name").unwrap_or(""))
        };
        let prefix = format!("{} TELL: ", name_of(self, usize::from(slot)));
        // A quote in front takes the last character with it.
        let said = match raw.strip_prefix('"') {
            Some(rest) => {
                let mut chars = rest.chars();
                chars.next_back();
                chars.as_str()
            }
            None => raw,
        };
        let said = cut(said, 62usize.saturating_sub(prefix.len()));
        // The name itself is left out, not the space after it.
        let said = said
            .find(to.as_str())
            .map_or(said, |at| &said[at + to.len()..]);
        let line = format!("{prefix}{}\n", clean(said));
        let found = (0..self.clients.len()).find(|&i| {
            self.clients[i].state == ClientState::Active
                && !self.clients[i].fake
                && name_of(self, i).eq_ignore_ascii_case(to)
        });
        if let Some(found) = found {
            self.say_to(vec![found as u8], &line);
        }
    }

    /// `Host_Drop_f` (hw.dll `0x102099d0`).
    pub(crate) fn client_drop(&mut self, slot: u8) {
        let name = self.views[usize::from(slot)]
            .userinfo
            .get("name")
            .unwrap_or("");
        let line = format!("{} dropped\n", clean(name));
        for other in 0..self.clients.len() {
            if !self.clients[other].is_free() {
                self.client_printf(other as u8, &line);
            }
        }
        self.kick(slot, "Client sent 'drop'");
    }

    /// `Host_Users_f` (hw.dll `0x1020f780`).
    fn console_users(&self) -> ConsoleOutcome {
        let mut text = String::from("userid : uniqueid : name\n------ : ---------: ----\n");
        let mut count = 0usize;
        for (index, client) in self.clients.iter().enumerate() {
            let name = self.views[index].userinfo.get("name").unwrap_or("");
            if client.is_free() || client.fake || name.is_empty() {
                continue;
            }
            count += 1;
            text.push_str(&format!(
                "{:>6} : {} : {}\n",
                client.userid,
                clean(&client.auth_id),
                clean(name)
            ));
        }
        text.push_str(&format!("{count} users\n"));
        output(text)
    }

    /// `Host_Stat_f` (hw.dll `0x101cfaa0`): the table of `status` in columns parted by tabs.
    fn console_stat(&mut self, args: &[String]) -> ConsoleOutcome {
        let lines = self.stat_lines(true);
        self.write_status_log(args, &lines);
        output(lines.concat())
    }

    /// `stat` from the client in `slot`: the same table without the addresses.
    pub(crate) fn client_stat(&mut self, slot: u8, args: &[String]) {
        let lines = self.stat_lines(false);
        self.write_status_log(args, &lines);
        for line in lines {
            self.client_printf(slot, &line);
        }
    }

    fn stat_lines(&mut self, console: bool) -> Vec<String> {
        let mut lines = self.status_lines(console);
        lines.truncate(6);
        lines[1] = format!(
            "version :  48/{PATCH_VERSION} {} insecure\n",
            self.cfg.build
        );
        lines.push(stat_row([
            "# ",
            "name    ",
            "userid   ",
            "uniqueid ",
            "frag",
            "time    ",
            "ping",
            "loss",
            "adr",
        ]));
        for (index, client) in self.clients.iter().enumerate() {
            if client.state != ClientState::Active {
                continue;
            }
            let name = clean(self.views[index].userinfo.get("name").unwrap_or(""));
            let seconds = (self.real_time - client.connected_at).max(0.0) as u64;
            let (h, m, s) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
            let time = if h > 0 {
                format!("{h:<2}:{m:02}:{s:02}")
            } else {
                format!("{m:02}:{s:02}")
            };
            let address = match client.addr {
                Some(cs_transport::PeerAddr::Udp(a)) if console => a.to_string(),
                Some(cs_transport::PeerAddr::Loopback(_)) if console => "loopback".to_string(),
                _ => String::new(),
            };
            lines.push(stat_row([
                &format!("{:<2}", index + 1),
                &format!("\"{name}\""),
                &format!("{:<7}", client.userid),
                &clean(&client.auth_id),
                &format!("{:<4}", self.game.client_frags(index as u8)),
                &time,
                &format!("{:<4}", client.pings.ping_ms()),
                &format!("{:<4}", client.loss_percent()),
                &address,
            ]));
        }
        let players = self.clients.iter().filter(|c| !c.is_free()).count();
        lines.push(format!("{players} users\n"));
        lines
    }

    /// `Host_Ping_f` (hw.dll `0x101ce9d0`), which only a client gets to run.
    pub(crate) fn client_ping(&mut self, slot: u8) {
        let mut lines = vec!["Client ping times:\n".to_string()];
        for (index, client) in self.clients.iter().enumerate() {
            if client.state != ClientState::Active {
                continue;
            }
            let name = clean(self.views[index].userinfo.get("name").unwrap_or(""));
            lines.push(format!("{:>4} {name}\n", client.pings.ping_ms()));
        }
        for line in lines {
            self.client_printf(slot, &line);
        }
    }

    /// `SV_BanId_f` (hw.dll `0x10206420`).
    fn console_banid(&mut self, args: &[String]) -> ConsoleOutcome {
        if !(2..=7).contains(&args.len()) {
            return output(
                "Usage:  banid <minutes> <uniqueid or #userid> { kick }\nUse 0 minutes for permanent\n",
            );
        }
        let minutes = ban_minutes(&args[0]);
        let target = &args[1];
        let kick = args.len() > 2 && args.last().is_some_and(|a| a.eq_ignore_ascii_case("kick"));
        let auth_id = match target.strip_prefix('#') {
            Some(rest) => {
                let number = match (rest, args.get(2)) {
                    ("", Some(next)) => next.as_str(),
                    ("", None) => return output("Insufficient arguments to banid\n"),
                    _ => rest,
                };
                let userid = cs_cvar::parser::atoi(number);
                let found = self
                    .clients
                    .iter()
                    .find(|c| !c.is_free() && !c.fake && c.userid == userid);
                match found {
                    Some(client) => client.auth_id.clone(),
                    None => {
                        return output(format!("SV_BanId_f:  Couldn't find #userid {userid}\n"));
                    }
                }
            }
            None => target.clone(),
        };
        if let Err(e) = self.bans.add_id(minutes, &auth_id, self.real_time) {
            return output(format!("{e}\n"));
        }
        let how_long = if minutes == 0.0 {
            "permanently".to_string()
        } else {
            format!("for {minutes:.2} minutes")
        };
        let logged = self.cvars.get_f32("sv_logbans") != 0.0;
        if !kick {
            if logged {
                self.logger.log(
                    self.real_time,
                    &format!("Ban: \"<><{auth_id}><>\" was banned \"{how_long}\" by \"Console\""),
                );
            }
            return output("");
        }
        let banned = self
            .clients
            .iter()
            .position(|c| !c.is_free() && !c.fake && c.auth_id.eq_ignore_ascii_case(&auth_id));
        if let Some(index) = banned {
            if logged {
                let name = clean(self.views[index].userinfo.get("name").unwrap_or(""));
                let userid = self.clients[index].userid;
                self.logger.log(
                    self.real_time,
                    &format!(
                        "Ban: \"{name}<{userid}><{auth_id}><>\" was kicked and banned \"{how_long}\" by \"Console\""
                    ),
                );
            }
            self.client_printf(
                index as u8,
                &format!("You have been kicked and banned {how_long} by the server op.\n"),
            );
            self.kick(index as u8, "Kicked and banned");
        }
        output("")
    }

    /// `SV_RemoveId_f` (hw.dll `0x1020d310`).
    fn console_removeid(&mut self, args: &[String]) -> ConsoleOutcome {
        let [id] = args else {
            return output("Usage:  removeid <uniqueid | #slotnumber>\n");
        };
        if id.is_empty() {
            return output("SV_RemoveId_f:  Id string is empty!\n");
        }
        self.bans.prune(self.real_time);
        if let Some(number) = id.strip_prefix('#') {
            let number = cs_cvar::parser::atoi(number);
            let removed = usize::try_from(number)
                .ok()
                .and_then(|n| self.bans.remove_id_at(n));
            return output(match removed {
                Some(auth_id) => {
                    format!("UserID filter removed for {}, id {auth_id}\n", clean(id))
                }
                None => format!("SV_RemoveId_f:  invalid slot #{number}\n"),
            });
        }
        if self.bans.remove_id(id) {
            output(format!("UserID filter removed for {}\n", clean(id)))
        } else {
            output(format!("removeid: couldn't find {}\n", clean(id)))
        }
    }

    /// `SV_AddIP_f` (hw.dll `0x10205eb0`).
    fn console_addip(&mut self, args: &[String]) -> ConsoleOutcome {
        const USAGE: &str = "Usage: addip <minutes> <ipaddress>\nUse 0 minutes for permanent\n";
        let [minutes, pattern] = args else {
            return output(USAGE);
        };
        let listed = self.bans.find_ip(pattern).is_some();
        if self
            .bans
            .add_ip(ban_minutes(minutes), pattern, self.real_time)
            .is_err()
        {
            return output(format!(
                "{}Invalid IP address!\n{USAGE}",
                bad_filter(pattern)
            ));
        }
        // A new filter drops the players it catches: with `sv_filterban` 0 those not on the
        // list (`SV_FilterPacket`, hw.dll `0x1020a310`).
        if !listed {
            let filterban = self.cvars.get_bool("sv_filterban");
            let mut caught = Vec::new();
            for i in 0..self.clients.len() {
                let client = &self.clients[i];
                if client.state != ClientState::Active || client.fake {
                    continue;
                }
                let Some(addr) = client.addr else {
                    continue;
                };
                let remote = self.peer_ip(&addr);
                let dropped = match addr {
                    // The host is never filtered out for not being listed.
                    cs_transport::PeerAddr::Loopback(_) => {
                        filterban && self.bans.is_ip_banned(&addr, self.real_time)
                    }
                    _ => self.bans.filter_packet_with_remote(
                        &addr,
                        remote,
                        filterban,
                        self.real_time,
                    ),
                };
                if dropped {
                    caught.push(i as u8);
                }
            }
            for slot in caught {
                self.client_printf(slot, "The server operator has added you to banned list\n");
                self.kick(slot, "Added to banned list");
            }
        }
        output("")
    }

    /// `SV_RemoveIP_f` (hw.dll `0x1020d230`).
    fn console_removeip(&mut self, args: &[String]) -> ConsoleOutcome {
        let pattern = args.first().map_or("", String::as_str);
        if self.bans.remove_ip(pattern) {
            output("IP filter removed.\n")
        } else if pattern.starts_with(|c: char| c.is_ascii_hexdigit()) || pattern.contains(':') {
            output(format!("removeip: couldn't find {}.\n", clean(pattern)))
        } else {
            output(bad_filter(pattern))
        }
    }

    /// `SV_WriteID_f` (hw.dll `0x10210170`): the bans for good go to the file of
    /// `bannedcfgfile`.
    fn console_writeid(&mut self) -> ConsoleOutcome {
        let filename = match resolve_ban_cfg_filename(self.cvars.get_str("bannedcfgfile")) {
            Ok(name) => name,
            Err(err) => return output(err),
        };
        let body = self.bans.write_id_cfg(self.real_time);
        self.write_ban_cfg(&filename, &body)
    }

    /// `SV_WriteIP_f` (hw.dll `0x10210070`): the file name is `listip.cfg`.
    fn console_writeip(&mut self) -> ConsoleOutcome {
        let body = self.bans.write_ip_cfg(self.real_time);
        self.write_ban_cfg("listip.cfg", &body)
    }

    fn write_ban_cfg(&self, filename: &str, body: &str) -> ConsoleOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = self.customizations.hpk_dir() {
            return match std::fs::write(dir.join(filename), body) {
                Ok(()) => output(format!("Writing {filename}.\n")),
                Err(_) => output(format!("Writing {filename}.\nCouldn't open {filename}\n")),
            };
        }
        // Without a game directory the text is all there is.
        output(format!("Writing {filename}.\n{body}"))
    }

    /// `SV_ServerLog_f` (hw.dll `0x10204590`).
    fn console_log(&mut self, args: &[String]) -> ConsoleOutcome {
        let [arg] = args else {
            let now = if self.logger.enabled {
                "currently logging"
            } else {
                "not currently logging"
            };
            return output(format!("usage:  log < on | off >\n{now}\n"));
        };
        if arg.eq_ignore_ascii_case("off") {
            if !self.logger.enabled {
                return output("");
            }
            #[cfg(not(target_arch = "wasm32"))]
            if self.logger.active_log_file().is_some() {
                self.logger.close_log_file(self.real_time);
            }
            self.logger.enabled = false;
            return output("Server logging disabled.\n");
        }
        if !arg.eq_ignore_ascii_case("on") {
            return output(format!(
                "log:  unknown parameter {}, 'on' and 'off' are valid\n",
                clean(arg)
            ));
        }
        let mp_logfile = self.cvars.get_f32("mp_logfile") != 0.0;
        let logsdir = self.cvars.get_str("logsdir").to_string();
        let game_dir = self.cfg.game_dir.clone();
        let build = self.cfg.build;
        self.logger.enabled = true;
        #[cfg(not(target_arch = "wasm32"))]
        if self.logger.active_log_file().is_some() && self.cvars.get_f32("sv_log_onefile") != 0.0 {
            return output("");
        }
        match self
            .logger
            .open_log_file(self.real_time, &logsdir, &game_dir, build, mp_logfile)
        {
            Some(rel) => output(format!("Server logging data to file {rel}\n")),
            // Without a game directory there is no file to write either.
            None => output("Server logging data to console.\n"),
        }
    }

    /// The address and port of the `logaddress` commands, or what is wrong with them. Names are
    /// not looked up, `localhost` apart.
    fn log_peer(command: &str, args: &[String]) -> Result<cs_transport::PeerAddr, String> {
        let [ip, port] = args else {
            return Err(format!("{command}:  usage\n{command} ip port\n"));
        };
        let port = cs_cvar::parser::atoi(port);
        let Some(port) = u16::try_from(port).ok().filter(|&p| p != 0) else {
            return Err(format!("{command}:  must specify a valid port\n"));
        };
        if ip.is_empty() {
            return Err(format!("{command}:  unparseable address\n"));
        }
        let host = if ip.eq_ignore_ascii_case("localhost") {
            "127.0.0.1"
        } else {
            ip
        };
        match host.parse::<std::net::IpAddr>() {
            Ok(host) => Ok(cs_transport::PeerAddr::Udp(std::net::SocketAddr::new(
                host, port,
            ))),
            Err(_) => Err(format!(
                "{command}:  unable to resolve {}:{port}\n",
                clean(ip)
            )),
        }
    }

    /// `SV_SetLogAddress_f` (hw.dll `0x10204650`).
    fn console_logaddress(&mut self, args: &[String]) -> ConsoleOutcome {
        match Self::log_peer("logaddress", args) {
            Ok(peer) => {
                self.logger.set_single_address(peer);
                output(format!("logaddress:  {}\n", address_text(&peer)))
            }
            Err(mut text) => {
                if let Some(peer) = self.logger.address.filter(|_| self.logger.enabled)
                    && args.len() != 2
                {
                    text.push_str(&format!("current:  {}\n", address_text(&peer)));
                }
                output(text)
            }
        }
    }

    /// The `current:` lines under the usage of `logaddress_add` and `logaddress_del`.
    fn log_address_list(&self) -> String {
        self.logger
            .addresses
            .iter()
            .map(|peer| format!("current:  {}\n", address_text(peer)))
            .collect()
    }

    /// `SV_AddLogAddress_f` (hw.dll `0x10204150`).
    fn console_logaddress_add(&mut self, args: &[String]) -> ConsoleOutcome {
        match Self::log_peer("logaddress_add", args) {
            Ok(peer) if self.logger.addresses.contains(&peer) => {
                output("logaddress_add:  address already in list\n")
            }
            Ok(peer) if self.logger.add_address(peer) => {
                output(format!("logaddress_add:  {}\n", address_text(&peer)))
            }
            Ok(_) => output("logaddress_add:  error allocating new node\n"),
            Err(mut text) => {
                if args.len() != 2 {
                    text.push_str(&self.log_address_list());
                }
                output(text)
            }
        }
    }

    /// `SV_DelLogAddress_f` (hw.dll `0x102043c0`).
    fn console_logaddress_del(&mut self, args: &[String]) -> ConsoleOutcome {
        match Self::log_peer("logaddress_del", args) {
            Ok(_) if self.logger.addresses.is_empty() => {
                output("logaddress_del:  No addresses added yet\n")
            }
            Ok(peer) if self.logger.remove_address(&peer) => {
                output(format!("deleting:  {}\n", address_text(&peer)))
            }
            Ok(_) => output("logaddress_del:  Couldn't find address in list\n"),
            Err(mut text) => {
                if args.len() != 2 {
                    text.push_str(&self.log_address_list());
                }
                output(text)
            }
        }
    }

    /// `Host_Version_f` (hw.dll `0x101d08a0`).
    fn console_version(&self) -> ConsoleOutcome {
        output(cs_cvar::engine_texts::version(
            self.cfg.build,
            !self.listen_server,
        ))
    }

    /// Whether `map` can be changed to; any name when the list of maps is not known.
    fn has_map(&self, map: &str) -> bool {
        self.available_maps.is_empty()
            || self
                .available_maps
                .iter()
                .any(|m| m.eq_ignore_ascii_case(map))
    }

    /// `Host_Maps_f` (hw.dll `0x101ce290`).
    fn console_maps(&self, args: &[String]) -> ConsoleOutcome {
        let current = [self.map.name.clone()];
        let maps = if self.available_maps.is_empty() {
            &current[..]
        } else {
            &self.available_maps
        };
        output(cs_cvar::engine_texts::maps(args, maps))
    }

    /// `Host_Map_f` (hw.dll `0x101cdf30`).
    fn console_map(&self, args: &[String], raw: &str) -> ConsoleOutcome {
        let Some(first) = args.first() else {
            return output("map <levelname> : changes server to specified map\n");
        };
        if raw.len() > 54 {
            return output("map change failed: command string is too long.\n");
        }
        let map = match first.len().checked_sub(4) {
            Some(at)
                if at > 0
                    && first
                        .get(at..)
                        .is_some_and(|e| e.eq_ignore_ascii_case(".bsp")) =>
            {
                &first[..at]
            }
            _ => first,
        };
        if !self.has_map(map) {
            return output(format!(
                "map change failed: '{}' not found on server.\n",
                clean(map)
            ));
        }
        change_to(map)
    }

    /// `Host_Changelevel_f` (hw.dll `0x101ccb80`).
    fn console_changelevel(&self, args: &[String]) -> ConsoleOutcome {
        let Some(map) = args.first() else {
            return output("changelevel <levelname> : continue game on a new level\n");
        };
        if !self.has_map(map) {
            return output(format!(
                "changelevel failed: '{}' not found on server.\n",
                clean(map)
            ));
        }
        change_to(map)
    }

    fn console_stats(&self) -> ConsoleOutcome {
        // `Host_Stats_f` (`swds.dll:0x101cd601`) skips fakeclients/bots (`fakeclient != 0`).
        let active = self
            .clients
            .iter()
            .filter(|c| !c.is_free() && !c.fake)
            .count();
        let users = self.next_userid.saturating_sub(1).max(0);
        let uptime_mins = ((self.real_time / 60.0).max(0.0)) as u64;
        let cpu = self.perf_stats.cpu_percent;
        let in_kb = self.perf_stats.in_kbps;
        let out_kb = self.perf_stats.out_kbps;
        let fps = self.perf_stats.fps;
        output(format!(
            "CPU   In    Out   Uptime  Users   FPS    Players\n{cpu:>5.2} {in_kb:>5.2} {out_kb:>5.2} {uptime_mins:>7} {users:>5} {fps:>7.2} {active:>7}\n"
        ))
    }

    fn console_echo(&self, args: &[String]) -> ConsoleOutcome {
        let words: String = args.iter().map(|a| format!("{} ", clean(a))).collect();
        output(words + "\n")
    }

    fn console_restart(&self) -> ConsoleOutcome {
        ConsoleOutcome::ChangeLevel(self.map.name.clone())
    }

    /// `Cvar_List_f` (`swds.dll:0x101bd940..0x101bdbe8`, strings `0x102b3760..0x102b3904`).
    fn console_cvarlist(&self, args: &[String]) -> ConsoleOutcome {
        if args.first().is_some_and(|a| a == "?") {
            return output(
                "CvarList log [Partial] : Logs cvars to file \"cvarlist.txt\" in the gamedir.\n",
            );
        }
        let mut archive_only = false;
        let mut server_only = false;
        let mut log_to_file = false;
        let mut partial: Option<String> = None;
        for arg in args {
            match arg.as_str() {
                "-a" => archive_only = true,
                "-s" => server_only = true,
                a if a.eq_ignore_ascii_case("log") => log_to_file = true,
                a => {
                    if partial.is_none() {
                        partial = Some(a.to_ascii_lowercase());
                    }
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let log_target: Option<(String, std::path::PathBuf)> = if log_to_file {
            let Some(dir) = self.customizations.hpk_dir() else {
                return output("Couldn't open [cvarlist00.txt] for writing!\n");
            };
            let mut chosen = None;
            for i in 0..100u32 {
                let fname = format!("cvarlist{i:02}.txt");
                let path = dir.join(&fname);
                if !path.exists() {
                    chosen = Some((fname, path));
                    break;
                }
            }
            let Some(pair) = chosen else {
                return output(
                    "Can't cvarlist! Too many existing cvarlist output files in the gamedir!\n",
                );
            };
            Some(pair)
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        if log_to_file {
            return output("Couldn't open [cvarlist00.txt] for writing!\n");
        }
        let mut names: Vec<&str> = self.cvars.vars().keys().map(String::as_str).collect();
        names.sort_unstable();
        let mut out = String::from("CVar List\n--------------\n");
        let mut file_lines = String::new();
        let mut count = 0usize;
        for name in names {
            let Some(c) = self.cvars.get(name) else {
                continue;
            };
            if archive_only && !c.flags.contains(cs_cvar::CVarFlags::ARCHIVE) {
                continue;
            }
            if server_only && !c.flags.contains(cs_cvar::CVarFlags::SERVER) {
                continue;
            }
            if let Some(ref p) = partial
                && !c.name.to_ascii_lowercase().starts_with(p)
            {
                continue;
            }
            let mut flags = String::new();
            if c.flags.contains(cs_cvar::CVarFlags::ARCHIVE) {
                flags.push_str(", a");
            }
            if c.flags.contains(cs_cvar::CVarFlags::SERVER) {
                flags.push_str(", sv");
            }
            if c.flags.contains(cs_cvar::CVarFlags::USERINFO) {
                flags.push_str(", i");
            }
            // The value as a number, whatever the text says (hw.dll `0x101bd570`).
            let value = cs_cvar::q_atof(&c.public_rules_value());
            let value = if value.trunc() == value {
                format!("{:>8}", value as i32)
            } else {
                format!("{value:>8.3}")
            };
            let line = format!("{:<15} : {value}{flags}\n", clean(&c.name));
            out.push_str(&line);
            if log_to_file {
                file_lines.push_str(&line);
            }
            count += 1;
        }
        match partial {
            Some(p) => out.push_str(&format!(
                "--------------\n{count:>3} CVars for [{}]\nCvarList ? for syntax\n",
                clean(&p)
            )),
            None => out.push_str(&format!(
                "--------------\n{count:>3} Total CVars\nCvarList ? for syntax\n"
            )),
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((fname, path)) = log_target {
            if std::fs::write(&path, &file_lines).is_err() {
                return output(format!("Couldn't open [{fname}] for writing!\n"));
            }
            out.push_str(&format!("cvarlist logged to {fname}\n"));
        }
        output(out)
    }

    /// `Cmd_List_f` (`swds.dll:0x101b5940..0x101b5b6f`, strings `0x102b2778..0x102b28c8`).
    fn console_cmdlist(&self, args: &[String]) -> ConsoleOutcome {
        if args.first().is_some_and(|a| a == "?") {
            return output(
                "CmdList log [Partial] : Logs commands to file \"cmdlist.txt\" in the gamedir.\n",
            );
        }
        let log_to_file = args.first().is_some_and(|a| a.eq_ignore_ascii_case("log"));
        let partial = if log_to_file {
            args.get(1).map(|a| a.to_ascii_lowercase())
        } else {
            args.first().map(|a| a.to_ascii_lowercase())
        };
        #[cfg(not(target_arch = "wasm32"))]
        let log_path: Option<std::path::PathBuf> = if log_to_file {
            let Some(dir) = self.customizations.hpk_dir() else {
                return output("Couldn't open [cmdlist.txt] for writing!\n");
            };
            Some(dir.join("cmdlist.txt"))
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        if log_to_file {
            return output("Couldn't open [cmdlist.txt] for writing!\n");
        }
        let mut cmds: Vec<&str> = SERVER_CONSOLE_COMMANDS.to_vec();
        cmds.sort_unstable();
        let mut out = String::from("Command List\n--------------\n");
        let mut file_lines = String::new();
        let mut count = 0usize;
        for cmd in cmds {
            if let Some(ref p) = partial
                && !cmd.starts_with(p)
            {
                continue;
            }
            let line = format!("{cmd:<16}\n");
            out.push_str(&line);
            if log_to_file {
                file_lines.push_str(&line);
            }
            count += 1;
        }
        match partial {
            Some(p) => out.push_str(&format!(
                "--------------\n{count:>3} Commands for [{}]\nCmdList ? for syntax\n",
                clean(&p)
            )),
            None => out.push_str(&format!(
                "--------------\n{count:>3} Total Commands\nCmdList ? for syntax\n"
            )),
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = log_path
            && std::fs::write(&path, &file_lines).is_err()
        {
            return output("Couldn't open [cmdlist.txt] for writing!\n");
        }
        output(out)
    }

    /// `Host_User_f` (hw.dll `0x1020f690`).
    fn console_user(&self, args: &[String]) -> ConsoleOutcome {
        let [wanted] = args else {
            return output("Usage: user <username / userid>\n");
        };
        let userid = cs_cvar::parser::atoi(wanted);
        let found = self.clients.iter().enumerate().find(|(index, client)| {
            let name = self.views[*index].userinfo.get("name").unwrap_or("");
            !client.is_free()
                && !client.fake
                && !name.is_empty()
                && (client.userid == userid || name == wanted)
        });
        let Some((index, _)) = found else {
            return output("User not in server.\n");
        };
        // The original takes the password out of the userinfo when the client connects.
        output(info_print(
            self.views[index]
                .userinfo
                .iter()
                .filter(|(key, _)| !key.eq_ignore_ascii_case("password")),
        ))
    }

    /// `SV_Serverinfo_f` (hw.dll `0x1020e220`): the game directory and what was set here.
    fn console_serverinfo(&mut self, args: &[String]) -> ConsoleOutcome {
        if args.is_empty() {
            let set = self.serverinfo.iter();
            let set = set.map(|(k, v)| (k.as_str(), v.as_str()));
            let pairs = std::iter::once(("*gamedir", self.cfg.game_dir.as_str())).chain(set);
            return output(format!("Server info settings:\n{}", info_print(pairs)));
        }
        if args.len() != 2 {
            return output("usage: serverinfo [ <key> <value> ]\n");
        }
        let raw_key = &args[0];
        let val = &args[1];
        if raw_key.starts_with('*') {
            return output("Star variables cannot be changed.\n");
        }
        if raw_key.is_empty()
            || raw_key.contains('\\')
            || raw_key.contains('"')
            || val.contains('\\')
            || val.contains('"')
        {
            return output("Can't set serverinfo key with invalid characters.\n");
        }
        let key = raw_key.to_ascii_lowercase();
        if let Some(c) = self.cvars.get(&key)
            && c.flags.contains(cs_cvar::CVarFlags::PROTECTED)
        {
            return output("Protected variables cannot be changed via serverinfo.\n");
        }
        if val.is_empty() {
            self.serverinfo.remove(&key);
        } else {
            self.serverinfo.insert(key.clone(), val.clone());
        }
        if self.cvars.get(&key).is_some() {
            self.cvars.set(&key, val.clone());
        }
        output("")
    }

    /// `SV_Localinfo_f` (hw.dll `0x1020bfa0`).
    fn console_localinfo(&mut self, args: &[String]) -> ConsoleOutcome {
        match args {
            [] => {
                let pairs = self.localinfo.iter().map(|(k, v)| (k.as_str(), v.as_str()));
                output(format!("Local info settings:\n{}", info_print(pairs)))
            }
            [key, _] if key.starts_with('*') => output("Star variables cannot be changed.\n"),
            [key, val] => {
                let key = key.to_ascii_lowercase();
                if val.is_empty() {
                    self.localinfo.remove(&key);
                } else {
                    self.localinfo.insert(key, val.clone());
                }
                output("")
            }
            _ => output("usage: localinfo [ <key> <value> ]\n"),
        }
    }

    /// The address of `setmaster add` and `remove`: `ip port` or `ip:port`.
    fn parse_master(args: &[String]) -> Option<cs_transport::PeerAddr> {
        let text = match args {
            [ip, port] => format!("{ip}:{port}"),
            [both] => both.clone(),
            _ => return None,
        };
        let addr = text.parse::<std::net::SocketAddr>().ok()?;
        Some(cs_transport::PeerAddr::Udp(addr))
    }

    fn console_setmaster(&mut self, args: &[String]) -> ConsoleOutcome {
        // `add`, `remove`, `clear` and `list` are ours; `enable` and `disable` say nothing
        // (hw.dll `0x10218bd0`).
        let usage = "Usage:\nSetmaster <enable | disable>\n";
        match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("list") => output(self.masters.list()),
            Some("enable") => {
                self.masters.enabled = true;
                output("")
            }
            Some("disable") => {
                self.masters.enabled = false;
                output("")
            }
            Some("clear") => {
                self.masters.clear();
                output("Master server list cleared.\n")
            }
            Some("add") => {
                let Some(peer) = Self::parse_master(&args[1..]) else {
                    return output(usage);
                };
                if self.masters.add(peer, self.real_time) {
                    output(format!("Adding master server {peer}\n"))
                } else {
                    output(format!(
                        "Master server {peer} already registered or list full\n"
                    ))
                }
            }
            Some("remove") => {
                let Some(peer) = Self::parse_master(&args[1..]) else {
                    return output(usage);
                };
                if self.masters.remove(&peer) {
                    output(format!("Removed master server {peer}\n"))
                } else {
                    output(format!("Master server {peer} not found\n"))
                }
            }
            _ => output(usage),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{StatusRow, status_row};

    #[test]
    fn a_status_row_is_the_originals() {
        let mut client = StatusRow {
            number: 2,
            name: "Player Name",
            userid: 67,
            id: "STEAM_ID",
            proxy: None,
            frags: 0,
            seconds: 56,
            ping: 14,
            loss: 0,
            address: Some("127.0.0.1:64245".parse().unwrap()),
        };
        assert_eq!(
            status_row(&client),
            "# 2 \"Player Name\" 67 STEAM_ID   0 00:56   14    0 127.0.0.1:64245\n"
        );
        client.name = "Al";
        client.number = 12;
        client.seconds = 3 * 3600 + 62;
        client.address = None;
        assert_eq!(
            status_row(&client),
            "#12     \"Al\" 67 STEAM_ID   0  3:01:02   14    0\n"
        );
        client.proxy = Some((3, 128, 30));
        assert_eq!(
            status_row(&client),
            "#12     \"Al\" 67 STEAM_ID hltv:3/128 delay:30  3:01:02\n"
        );
    }
}
