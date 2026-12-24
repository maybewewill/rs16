//! Commands of the original client that only answer, flip a switch, or ask the program around the
//! registry to do something ([`EngineAction::Engine`]). Addresses are of `hw.dll`, or of
//! `client.dll` where they start with `0x100`.

use std::borrow::Cow;

use crate::{CVarRegistry, EngineAction, parser};

/// The command buttons of the original that `cmdlist` names.
const SPEC_SWITCHES: &[&str] = &["spec_drawnames", "spec_drawcone", "spec_drawstatus"];

/// What `spec_drawX <value>` lines of a `config.cfg` this program wrote before mean: the plain
/// names were cvars then, now they are commands that flip `spec_drawX_internal`. The value wins
/// over the unused `_internal` line. Every other line is returned as it is.
pub fn migrate_config_cfg(text: &str) -> Cow<'_, str> {
    let old: Vec<&str> = SPEC_SWITCHES
        .iter()
        .filter(|name| text.lines().any(|line| plain_setting(line, name).is_some()))
        .copied()
        .collect();
    if old.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 32);
    for line in text.lines() {
        let first = line.split_whitespace().next().unwrap_or("");
        if old.iter().any(|name| first == format!("{name}_internal")) {
            continue;
        }
        match old
            .iter()
            .find_map(|name| Some((name, plain_setting(line, name)?)))
        {
            Some((name, value)) => out.push_str(&format!("{name}_internal \"{value}\"")),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    Cow::Owned(out)
}

/// The value of a `name "value"` line.
fn plain_setting<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix(name)?;
    let value = rest.strip_prefix([' ', '\t'])?.trim().trim_matches('"');
    (!value.is_empty()).then_some(value)
}

impl CVarRegistry {
    /// How many lines of the console show over the game (`contimes`).
    pub fn notify_lines(&self) -> usize {
        self.notify_lines
    }

    /// The `maxplayers` typed for the next server of this program.
    pub fn max_players(&self) -> Option<u8> {
        (self.max_players != 0).then_some(self.max_players)
    }

    pub fn set_max_players(&mut self, count: u8) {
        self.max_players = count;
    }

    /// `cam_snapto` as the camera reads it: `snapto` flips the number and leaves the text.
    pub fn cam_snapto(&self) -> bool {
        (self.get_f32("cam_snapto") != 0.0) != self.snapto_flipped
    }

    /// Runs the text of a script file. A `config.cfg` this program wrote before is read as
    /// [`migrate_config_cfg`] says.
    pub fn execute_file(&mut self, name: &str, text: &str) -> Vec<EngineAction> {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if file.eq_ignore_ascii_case("config.cfg") {
            self.execute_script(&migrate_config_cfg(text))
        } else {
            self.execute_script(text)
        }
    }

    /// Runs `cmd` when it is one of these commands.
    pub(crate) fn original_command(
        &mut self,
        cmd: &str,
        args: &[String],
        actions: &mut Vec<EngineAction>,
    ) -> bool {
        let host = |actions: &mut Vec<EngineAction>| {
            actions.push(EngineAction::Engine(cmd.to_string(), args.to_vec()));
        };
        match cmd {
            // These work Steam, the game's input sets, its OpenGL shaders or the career mode's
            // sounds. `spec_decal` sprays for a HLTV spectator only (0x10058450).
            "_careeraudio"
            | "inputset_game"
            | "inputset_menu"
            | "richpresence_gamemode"
            | "richpresence_nicemap"
            | "richpresence_override"
            | "richpresence_update"
            | "show_osk"
            | "gl_reloadshaders"
            | "spec_decal" => {}
            "spec_drawnames" | "spec_drawcone" | "spec_drawstatus" | "hud_saytext" => {
                // 0x10058620, 0x100585d0, 0x10058670, 0x10063e20
                let name = format!("{cmd}_internal");
                let next = if self.get_f32(&name) == 0.0 { "1" } else { "0" };
                self.set(&name, next);
            }
            // 0x10059b70
            "snapto" => self.snapto_flipped = !self.snapto_flipped,
            // 0x101a2db0. Only the one game folder is played, so naming another changes nothing.
            "gamedir" => self.info("gamedir is cstrike"),
            // 0x101a3a00, 0x101a3840. Multicast groups are not joined.
            "listen" => match args.first() {
                None => self.info("usage: listen <IP>"),
                Some(address) => {
                    let group = address.split(':').next().unwrap_or("");
                    if !group
                        .parse::<std::net::Ipv4Addr>()
                        .is_ok_and(|ip| ip.is_multicast())
                    {
                        self.info(format!("{address} is not a class D IP."));
                    }
                }
            },
            // 0x10198df0. The game gauge counts a demo like `timedemo`.
            "gg" => match args {
                [name] => actions.push(EngineAction::TimeDemo(name.clone())),
                _ => self.info("gg <demoname> : Game Gauge 99"),
            },
            // 0x101a1130
            "upload" => {
                let name = args.first().map_or("", String::as_str);
                if name.is_empty() {
                    self.info("Upload without filename");
                } else if self.get_f32("cl_allowupload") == 0.0 {
                    self.info("Ingoring decal upload ( cl_allow_upload is 0 )");
                } else if name.len() != 36 || !name.starts_with("!MD5") {
                    self.info("Ingoring upload of non-customization");
                } else {
                    host(actions);
                }
            }
            // 0x101a2d70
            "fullserverinfo" => match args {
                [_] => host(actions),
                _ => self.info("usage: fullserverinfo <complete info string>"),
            },
            // 0x101bc250
            "contimes" => match args {
                [lines] => {
                    self.notify_lines = parser::atoi(lines).clamp(4, 64) as usize;
                    self.info(format!("{} lines will overlay.", self.notify_lines));
                }
                _ => self.info(format!(
                    "contimes <n>\nShow <n> overlay lines [4-64].\n{} current overlay lines.",
                    self.notify_lines
                )),
            },
            // 0x101cf740
            "soundfade" => {
                if args.len() != 2 && args.len() != 4 {
                    self.info("soundfade <percent> <hold> [<out> <int>]");
                } else {
                    let number = |i: usize, most: i32| {
                        args.get(i)
                            .map_or(0, |a| parser::atoi(a).clamp(0, most))
                            .to_string()
                    };
                    let fade = vec![
                        number(0, 100),
                        number(1, 255),
                        number(2, 255),
                        number(3, 255),
                    ];
                    actions.push(EngineAction::Engine(cmd.to_string(), fade));
                }
            }
            // 0x1020f020: the server's own command, which the client has too.
            "spawn" => self.info(if args.len() == 2 {
                "spawn is not valid from the console"
            } else {
                "spawn is not valid"
            }),
            // 0x101cc8f0: `map`, with the career flag set.
            "career" => match args.first() {
                Some(map) => {
                    let map = map.strip_suffix(".bsp").unwrap_or(map);
                    actions.push(EngineAction::LoadMap(map.to_string()));
                }
                None => self.info("map <levelname> : changes server to specified map"),
            },
            // 0x101cd7f0. It switches the engine's own model drawing, which the client DLL of the
            // original replaces, so nothing is seen.
            "interp" => {
                self.interp_off = !self.interp_off;
                self.info(if self.interp_off {
                    "Frame Interpolation OFF"
                } else {
                    "Frame Interpolation ON"
                });
            }
            // 0x1019c730
            "waveplaylen" => match args {
                [_] => host(actions),
                _ => self.info(
                    "waveplaylen <wave file name>: returns approximate number of milliseconds a \
                     wave file will take to play.",
                ),
            },
            "autosave" | "entities" | "envmap" | "flush" | "gl_dump" | "gl_texels"
            | "hideconsole" | "hpkextract" | "hpklist" | "hpkremove" | "hpkval" | "load"
            | "maxplayers" | "pointfile" | "removedemo" | "save" | "soundinfo" | "soundlist"
            | "spec_help" | "timerefresh" => host(actions),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::migrate_config_cfg;
    use crate::{CVarRegistry, EngineAction};

    /// What `line` prints, and what it asks the host to do, while connected to a server.
    fn typed(reg: &mut CVarRegistry, line: &str) -> (Vec<String>, Vec<EngineAction>) {
        reg.set_forward_unknown(true);
        let before = reg.log_count();
        let actions = reg.execute_script(line);
        let said = reg.log_since(before).map(|l| l.text.clone()).collect();
        (said, actions)
    }

    fn says(reg: &mut CVarRegistry, line: &str, expected: &str) {
        let (said, actions) = typed(reg, line);
        assert_eq!(said, [expected], "{line}");
        assert!(actions.is_empty(), "{line}: {actions:?}");
    }

    #[test]
    fn the_answers_are_the_recorded_ones() {
        let mut reg = CVarRegistry::default();
        for (line, answer) in [
            ("gamedir", "gamedir is cstrike"),
            ("listen", "usage: listen <IP>"),
            ("listen 10.0.0.1", "10.0.0.1 is not a class D IP."),
            ("upload", "Upload without filename"),
            ("upload x", "Ingoring upload of non-customization"),
            ("gg", "gg <demoname> : Game Gauge 99"),
            (
                "fullserverinfo",
                "usage: fullserverinfo <complete info string>",
            ),
            (
                "contimes",
                "contimes <n>\nShow <n> overlay lines [4-64].\n4 current overlay lines.",
            ),
            ("contimes 3", "4 lines will overlay."),
            ("contimes 100", "64 lines will overlay."),
            ("soundfade", "soundfade <percent> <hold> [<out> <int>]"),
            ("spawn", "spawn is not valid"),
            ("spawn 1 2", "spawn is not valid from the console"),
            (
                "career",
                "map <levelname> : changes server to specified map",
            ),
            ("interp", "Frame Interpolation OFF"),
            ("interp", "Frame Interpolation ON"),
            (
                "waveplaylen",
                "waveplaylen <wave file name>: returns approximate number of milliseconds a wave \
                 file will take to play.",
            ),
        ] {
            says(&mut reg, line, answer);
        }
        assert_eq!(reg.notify_lines(), 64);
    }

    #[test]
    fn the_silent_commands_stay_on_this_machine() {
        let mut reg = CVarRegistry::default();
        for line in [
            "_careeraudio",
            "inputset_game",
            "inputset_menu",
            "richpresence_gamemode",
            "richpresence_nicemap",
            "richpresence_override",
            "richpresence_update",
            "show_osk",
            "gl_reloadshaders",
            "spec_decal",
            "spec_drawnames",
            "spec_drawcone",
            "spec_drawstatus",
            "hud_saytext",
            "snapto",
        ] {
            let (said, actions) = typed(&mut reg, line);
            assert!(
                said.is_empty() && actions.is_empty(),
                "{line}: {said:?} {actions:?}"
            );
        }
    }

    #[test]
    fn the_rest_is_run_by_the_host_and_never_forwarded() {
        let mut reg = CVarRegistry::default();
        for line in [
            "autosave",
            "entities",
            "envmap zz",
            "flush",
            "gl_dump",
            "gl_texels",
            "hideconsole",
            "hpkextract",
            "hpklist",
            "hpkremove",
            "hpkval",
            "load",
            "maxplayers 5",
            "pointfile",
            "removedemo",
            "save",
            "soundinfo",
            "soundlist",
            "spec_help",
            "timerefresh",
            "waveplaylen misc/talk.wav",
            "fullserverinfo a",
        ] {
            let mut words = line.split(' ').map(str::to_string);
            let name = words.next().unwrap();
            let (said, actions) = typed(&mut reg, line);
            assert!(said.is_empty(), "{line}: {said:?}");
            assert_eq!(
                actions,
                [EngineAction::Engine(name, words.collect())],
                "{line}"
            );
        }
    }

    #[test]
    fn the_camera_and_score_buttons_stay_on_this_machine() {
        let mut reg = CVarRegistry::default();
        reg.set_forward_unknown(true);
        for name in [
            "camdistance",
            "cammousemove",
            "camout",
            "camin",
            "camyawright",
            "camyawleft",
            "campitchdown",
            "campitchup",
            "break",
            "score",
            "alt1",
        ] {
            for sign in ['+', '-'] {
                let actions = reg.execute_script(&format!("{sign}{name}"));
                assert!(
                    matches!(actions[..], [EngineAction::ActionInput { .. }]),
                    "{sign}{name}: {actions:?}"
                );
            }
        }
    }

    #[test]
    fn gg_times_a_demo_and_career_starts_a_map() {
        let mut reg = CVarRegistry::default();
        assert_eq!(
            typed(&mut reg, "gg a").1,
            [EngineAction::TimeDemo("a".into())]
        );
        assert_eq!(
            typed(&mut reg, "career de_dust.bsp").1,
            [EngineAction::LoadMap("de_dust".into())]
        );
    }

    #[test]
    fn soundfade_hands_over_four_bounded_numbers() {
        let mut reg = CVarRegistry::default();
        let fade = |values: &[&str]| {
            [EngineAction::Engine(
                "soundfade".into(),
                values.iter().map(ToString::to_string).collect(),
            )]
        };
        assert_eq!(
            typed(&mut reg, "soundfade 200 300").1,
            fade(&["100", "255", "0", "0"])
        );
        assert_eq!(
            typed(&mut reg, "soundfade 50 2 3 4").1,
            fade(&["50", "2", "3", "4"])
        );
    }

    #[test]
    fn the_spectator_and_chat_switches_flip_the_internal_cvars() {
        let mut reg = CVarRegistry::default();
        for name in [
            "spec_drawnames",
            "spec_drawcone",
            "spec_drawstatus",
            "hud_saytext",
        ] {
            let internal = format!("{name}_internal");
            assert!(reg.get(name).is_none(), "{name} is a command, not a cvar");
            // An argument is not looked at.
            typed(&mut reg, &format!("{name} 1"));
            assert_eq!(reg.get_str(&internal), "0", "{name}");
            typed(&mut reg, name);
            assert_eq!(reg.get_str(&internal), "1", "{name}");
        }
    }

    #[test]
    fn snapto_turns_the_number_and_leaves_the_text_until_a_set() {
        let mut reg = CVarRegistry::default();
        assert!(!reg.cam_snapto());
        typed(&mut reg, "snapto");
        assert!(reg.cam_snapto());
        assert_eq!(reg.get_str("cam_snapto"), "0");
        typed(&mut reg, "cam_snapto 0");
        assert!(!reg.cam_snapto());
        typed(&mut reg, "snapto;snapto");
        assert!(!reg.cam_snapto());
    }

    #[test]
    fn an_old_config_cfg_keeps_its_spectator_switches() {
        let old = "spec_drawcone \"0\"\nspec_drawcone_internal \"1\"\nspec_drawnames \"1\"\n\
                   spec_drawnames_internal \"1\"\nsensitivity \"2\"\n";
        let new = "spec_drawcone_internal \"0\"\nspec_drawnames_internal \"1\"\n\
                   sensitivity \"2\"\n";
        assert_eq!(migrate_config_cfg(old), new);
        assert_eq!(migrate_config_cfg(new), new);

        for name in ["config.cfg", "cstrike\\config.cfg"] {
            let mut reg = CVarRegistry::default();
            reg.execute_file(name, old);
            assert_eq!(reg.get_str("spec_drawcone_internal"), "0");
            assert_eq!(reg.get_str("spec_drawnames_internal"), "1");
        }
        // Any other file runs the command, whatever stands behind it.
        let mut reg = CVarRegistry::default();
        reg.execute_file("autoexec.cfg", "spec_drawnames \"1\"\n");
        assert_eq!(reg.get_str("spec_drawnames_internal"), "0");
    }

    #[test]
    fn cmdlist_names_every_command_of_the_original_that_was_missing() {
        let mut reg = CVarRegistry::default();
        let (said, _) = typed(&mut reg, "cmdlist");
        let listed: Vec<&str> = said.iter().flat_map(|s| s.lines()).map(str::trim).collect();
        let mut names: Vec<String> = "entities fullserverinfo gamedir gg listen removedemo upload \
            spec_drawstatus spec_drawcone spec_drawnames spec_help spec_decal hud_saytext snapto \
            _careeraudio autosave career cmd contimes envmap flush gl_dump gl_reloadshaders \
            gl_texels hideconsole hpkextract hpklist hpkremove hpkval inputset_game inputset_menu \
            interp load save maxplayers pointfile richpresence_gamemode richpresence_nicemap \
            richpresence_override richpresence_update show_osk soundinfo soundlist timerefresh \
            waveplaylen mcache delta_stats delta_clear soundfade spawn"
            .split_whitespace()
            .map(str::to_string)
            .collect();
        for button in "camdistance cammousemove camout camin camyawright camyawleft campitchdown \
                       campitchup break score alt1"
            .split_whitespace()
        {
            names.push(format!("+{button}"));
            names.push(format!("-{button}"));
        }
        for name in names {
            // `cmdlist` cuts names at sixteen letters.
            let short: String = name.chars().take(16).collect();
            assert!(listed.contains(&short.as_str()), "{name}");
        }
    }
}
