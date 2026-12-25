//! What the console suggests while a line is typed (`CGameConsoleDialog`, GameUI.dll), and the
//! lines it remembers.

use std::collections::VecDeque;

use crate::{CVarFlags, CVarRegistry, KNOWN_COMMANDS};

/// As many lines as the console remembers (0x10028720).
pub const MAX_HISTORY: usize = 100;

/// One suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionEntry {
    /// What the keys put into the line.
    pub fill: String,
    /// What the list shows, and what a click puts into the line: a cvar with its value.
    pub display: String,
    pub is_cvar: bool,
}

impl CompletionEntry {
    fn plain(text: &str) -> Self {
        Self {
            fill: text.to_string(),
            display: text.to_string(),
            is_cvar: false,
        }
    }
}

/// The commands of the original in the order of the engine's list, which the suggestions keep: first
/// those of the client and of the menu, newest first, then the engine's own by their names.
const COMMAND_ORDER: &[&str] = &[
    "appenddemo",
    "cl_messages",
    "commentator",
    "connect",
    "disconnect",
    "endmovie",
    "entities",
    "fullserverinfo",
    "gamedir",
    "gg",
    "httpstop",
    "list",
    "listdemo",
    "listen",
    "pingservers",
    "playdemo",
    "rcon",
    "record",
    "removedemo",
    "retry",
    "setdemoinfo",
    "slist",
    "snapshot",
    "spec_pos",
    "startmovie",
    "stop",
    "swapdemo",
    "timedemo",
    "upload",
    "viewdemo",
    "voice_showbanned",
    "spec_autodirector",
    "spec_drawstatus",
    "spec_drawcone",
    "spec_drawnames",
    "togglescores",
    "spec_menu",
    "spec_help",
    "spec_decal",
    "spec_toggleinset",
    "spec_mode",
    "hud_saytext",
    "hideradar",
    "drawradar",
    "toggleradarscale",
    "clearplayers",
    "trackplayer",
    "adjust_crosshair",
    "invprev",
    "invnext",
    "cancelselect",
    "slot10",
    "slot9",
    "slot8",
    "slot7",
    "slot6",
    "slot5",
    "slot4",
    "slot3",
    "slot2",
    "slot1",
    "-nvgadjust",
    "+nvgadjust",
    "buy",
    "rebuy",
    "autobuy",
    "gunsmoke",
    "-commandmenu",
    "+commandmenu",
    "joyadvancedupdate",
    "force_centerview",
    "snapto",
    "-camdistance",
    "+camdistance",
    "-cammousemove",
    "+cammousemove",
    "firstperson",
    "thirdperson",
    "-camout",
    "+camout",
    "-camin",
    "+camin",
    "-camyawright",
    "+camyawright",
    "-camyawleft",
    "+camyawleft",
    "-campitchdown",
    "+campitchdown",
    "-campitchup",
    "+campitchup",
    "-break",
    "+break",
    "-graph",
    "+graph",
    "-showscores",
    "+showscores",
    "-score",
    "+score",
    "-alt1",
    "+alt1",
    "-reload",
    "+reload",
    "-duck",
    "+duck",
    "-jlook",
    "+jlook",
    "-mlook",
    "+mlook",
    "-klook",
    "+klook",
    "impulse",
    "-jump",
    "+jump",
    "-use",
    "+use",
    "-attack2",
    "+attack2",
    "-attack",
    "+attack",
    "-speed",
    "+speed",
    "-moveright",
    "+moveright",
    "-moveleft",
    "+moveleft",
    "-strafe",
    "+strafe",
    "-lookdown",
    "+lookdown",
    "-lookup",
    "+lookup",
    "-back",
    "+back",
    "-forward",
    "+forward",
    "-right",
    "+right",
    "-left",
    "+left",
    "-movedown",
    "+movedown",
    "-moveup",
    "+moveup",
    "dem_save",
    "dem_start",
    "dem_speed",
    "dem_pause",
    "dem_forcehltv",
    "dem_jump",
    "condump",
    "+voicerecord",
    "-voicerecord",
    "_careeraudio",
    "_restart",
    "_setaddons_folder",
    "_setgamedir",
    "_sethdmodels",
    "_setrenderer",
    "_setvideomode",
    "addip",
    "alias",
    "autosave",
    "banid",
    "bind",
    "career",
    "cd",
    "changelevel",
    "changelevel2",
    "clear",
    "cmd",
    "cmdlist",
    "condebug",
    "contimes",
    "cvarlist",
    "delta_clear",
    "delta_stats",
    "demos",
    "dlfile",
    "dropclient",
    "echo",
    "envmap",
    "escape",
    "exec",
    "exit",
    "flush",
    "fly",
    "fullinfo",
    "fullupdate",
    "gl_dump",
    "gl_reloadshaders",
    "gl_texels",
    "god",
    "heartbeat",
    "hideconsole",
    "hpkextract",
    "hpklist",
    "hpkremove",
    "hpkval",
    "inputset_game",
    "inputset_menu",
    "interp",
    "kick",
    "kill",
    "listid",
    "listip",
    "load",
    "localinfo",
    "log",
    "logaddress",
    "logaddress_add",
    "logaddress_del",
    "map",
    "maps",
    "maxplayers",
    "mcache",
    "messagemode",
    "messagemode2",
    "motd",
    "motd_write",
    "mp3",
    "new",
    "noclip",
    "notarget",
    "pause",
    "ping",
    "play",
    "playvol",
    "pointfile",
    "quit",
    "reconnect",
    "reload",
    "removeid",
    "removeip",
    "resetrcon",
    "restart",
    "richpresence_gamemode",
    "richpresence_nicemap",
    "richpresence_override",
    "richpresence_update",
    "save",
    "say",
    "say_team",
    "screenshot",
    "sendents",
    "sendres",
    "serverinfo",
    "setinfo",
    "setmaster",
    "setpause",
    "show_osk",
    "showinfo",
    "shutdownserver",
    "sizedown",
    "sizeup",
    "soundfade",
    "soundinfo",
    "soundlist",
    "spawn",
    "speak",
    "spk",
    "startdemos",
    "stat",
    "stats",
    "status",
    "stopdemo",
    "stopsound",
    "stuffcmds",
    "tell",
    "timerefresh",
    "toggleconsole",
    "unbind",
    "unbindall",
    "unpause",
    "user",
    "users",
    "version",
    "viewframe",
    "viewmodel",
    "viewnext",
    "viewprev",
    "wait",
    "waveplaylen",
    "writecfg",
    "writeid",
    "writeip",
];

/// The commands that begin with `start`: the original's, then those only this game has.
fn commands_from(start: &str) -> impl Iterator<Item = &'static str> {
    let own = KNOWN_COMMANDS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !COMMAND_ORDER.contains(name));
    COMMAND_ORDER
        .iter()
        .copied()
        .chain(own)
        .filter(move |name| begins_with(name, start))
}

fn begins_with(name: &str, start: &str) -> bool {
    name.get(..start.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(start))
}

impl CVarRegistry {
    /// The suggestions for `input` (0x1002a0a0): the remembered lines while nothing is typed, then
    /// the commands and after them the cvars that begin with it. Behind a blank there is nothing
    /// to suggest, but with `con_complete_maps` the maps of `map` and `changelevel`.
    pub fn completion_entries(
        &self,
        input: &str,
        available_maps: &[String],
    ) -> Vec<CompletionEntry> {
        if input.is_empty() {
            let lines = self.history.iter();
            return lines.map(|line| CompletionEntry::plain(line)).collect();
        }
        if let Some((command, start)) = input.split_once(' ') {
            let command = command.to_ascii_lowercase();
            if !matches!(command.as_str(), "map" | "changelevel")
                || !self.get_bool("con_complete_maps")
            {
                return Vec::new();
            }
            let mut maps: Vec<&String> = available_maps
                .iter()
                .filter(|map| begins_with(map, start.trim_start()))
                .collect();
            maps.sort();
            maps.dedup();
            return maps
                .into_iter()
                .map(|map| CompletionEntry::plain(&format!("{command} {map}")))
                .collect();
        }
        let cvars = self.vars.values().filter(|v| begins_with(&v.name, input));
        commands_from(input)
            .map(CompletionEntry::plain)
            .chain(cvars.map(|cvar| {
                let value = if cvar.flags.contains(CVarFlags::PROTECTED) && !cvar.value.is_empty() {
                    "***PROTECTED***"
                } else {
                    &cvar.value
                };
                CompletionEntry {
                    fill: cvar.name.clone(),
                    display: format!("{} {value}", cvar.name),
                    is_cvar: true,
                }
            }))
            .collect()
    }

    /// The lines sent from the console, oldest first.
    pub fn history(&self) -> &VecDeque<String> {
        &self.history
    }

    /// Remembers a line that was sent, even an empty one (0x10028720): without the blanks at its
    /// end, and only as the newest one if it was there before.
    pub(crate) fn remember_line(&mut self, line: &str) {
        let line = line.trim_end_matches(' ');
        self.history.retain(|old| !old.eq_ignore_ascii_case(line));
        if self.history.len() >= MAX_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(line.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(reg: &CVarRegistry, input: &str) -> Vec<String> {
        let entries = reg.completion_entries(input, &[]);
        entries.into_iter().map(|entry| entry.display).collect()
    }

    #[test]
    fn commands_come_in_the_originals_order_and_cvars_with_their_value_after_them() {
        let reg = CVarRegistry::new_with_defaults();
        // Seen in the original at "cl" and "a".
        assert_eq!(
            shown(&reg, "cl")[..5],
            [
                "cl_messages",
                "clearplayers",
                "clear",
                "cl_autobuy",
                "cl_rebuy"
            ]
        );
        let cvars = shown(&reg, "CL_ALLOWD");
        assert_eq!(cvars, ["cl_allowdownload 1"]);
        assert_eq!(
            shown(&reg, "a")[..5],
            [
                "appenddemo",
                "adjust_crosshair",
                "autobuy",
                "addip",
                "alias"
            ]
        );
    }

    #[test]
    fn every_command_of_the_order_is_known_and_none_comes_twice() {
        for (i, name) in COMMAND_ORDER.iter().enumerate() {
            assert!(
                KNOWN_COMMANDS.iter().any(|(known, _)| known == name),
                "{name}"
            );
            assert!(!COMMAND_ORDER[..i].contains(name), "{name} twice");
        }
        assert_eq!(commands_from("").count(), {
            let mut names: Vec<_> = KNOWN_COMMANDS.iter().map(|(name, _)| *name).collect();
            names.sort_unstable();
            names.dedup();
            names.len()
        });
    }

    #[test]
    fn aliases_are_not_suggested_and_a_blank_ends_the_suggestions() {
        let mut reg = CVarRegistry::new_with_defaults();
        reg.execute_script("alias my_buy_kit \"ak47; vesthelm\"");
        assert_eq!(shown(&reg, "my_buy"), [""; 0]);
        assert_eq!(shown(&reg, "sv_gravity "), [""; 0]);
    }

    #[test]
    fn map_names_are_suggested_only_when_asked_for() {
        let mut reg = CVarRegistry::new_with_defaults();
        let maps = ["de_inferno", "de_dust2", "cs_office"].map(String::from);
        assert_eq!(reg.completion_entries("map de_", &maps), []);
        reg.set("con_complete_maps", "1");
        let entries = reg.completion_entries("map DE_", &maps);
        let fills: Vec<_> = entries.iter().map(|e| e.fill.as_str()).collect();
        assert_eq!(fills, ["map de_dust2", "map de_inferno"]);
    }

    #[test]
    fn a_password_is_not_shown() {
        let mut reg = CVarRegistry::new_with_defaults();
        reg.set("rcon_password", "hidden");
        assert_eq!(shown(&reg, "rcon_pass"), ["rcon_password ***PROTECTED***"]);
    }

    #[test]
    fn an_empty_line_suggests_the_lines_that_were_sent() {
        let mut reg = CVarRegistry::new_with_defaults();
        for line in ["echo a ", "path", "ECHO A", "path  "] {
            reg.execute_console_line(line);
        }
        assert_eq!(shown(&reg, ""), ["ECHO A", "path"]);
        reg.execute_console_line("");
        assert_eq!(shown(&reg, ""), ["ECHO A", "path", ""]);
        for i in 0..200 {
            reg.execute_console_line(&format!("echo {i}"));
        }
        assert_eq!(reg.history().len(), MAX_HISTORY);
        assert_eq!(reg.history().back().unwrap(), "echo 199");
    }
}
