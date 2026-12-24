//! Cvars that only the original needs (hw.dll, mp.dll and GameUI.dll of build 10210, with their
//! defaults and flags): they stand in old config files, and some have an effect here too.

use crate::{CVarFlags, CVarRegistry, EngineAction};

const N: CVarFlags = CVarFlags::NONE;
const SERVER: CVarFlags = CVarFlags::SERVER;
const SPONLY: CVarFlags = CVarFlags::SPONLY;
const ONE_COMMAND: CVarFlags = CVarFlags::ONE_COMMAND;

/// Name, default, flags, description.
type Row = (&'static str, &'static str, CVarFlags, &'static str);

#[rustfmt::skip]
const CVARS: [Row; 83] = [
    // Drawing
    ("r_drawentities", "1", N, "0 leaves out brush entities, models and sprites, 2 draws the bones, 3 the hit boxes, 4 model and hit boxes; only in a game with one place or with sv_cheats 1"),
    ("r_dynamic", "1", N, "0 leaves the light maps as they are: no light from shots and explosions, no flickering lamps; only in a game with one place"),
    ("r_novis", "0", N, "1 draws the whole map instead of what can be seen from here; only in a game with one place"),
    ("r_norefresh", "0", N, "1 stops drawing the world: the last picture stays below the HUD"),
    ("gl_wireframe", "0", SPONLY, "1 draws the edges of the world's polygons, 2 also those behind walls; only in a game with one place"),
    ("r_wadtextures", "0", N, "1 takes a map's own textures from the wad files instead, from the next map on"),
    ("r_wateralpha", "1", N, "Water that can be seen through, in the original only without multitexturing; no effect"),
    ("r_mirroralpha", "1", N, "Mirrors, in the original only without multitexturing; no effect"),
    ("r_cullsequencebox", "1", N, "How the original leaves out models that are out of the picture; no effect"),
    ("r_mmx", "0", N, "Read by nobody in the original; no effect"),
    ("d_spriteskip", "0", N, "Read by nobody in the original; no effect"),
    ("gl_cull", "1", N, "Leaves out faces that look away; the original switches it on again with the first model; no effect"),
    ("gl_affinemodels", "0", N, "A hint to old graphics cards; no effect"),
    ("gl_display_lists", "0", N, "How the original sends the world to the graphics card; no effect"),
    ("gl_palette_tex", "1", N, "Textures with palettes on old graphics cards; no effect"),
    ("gl_reduce_shader_changes", "1", N, "The order in which the original draws the world; no effect"),
    ("gl_ztrick_old", "0", N, "Saves clearing the depth buffer on old graphics cards; no effect"),
    // Camera
    ("chase_active", "0", SPONLY, "1 shows the player from behind; only in a game with one place"),
    ("chase_back", "100", SPONLY, "How far behind the player the chase_active camera stands"),
    ("chase_right", "0", SPONLY, "How far to the side of the player the chase_active camera stands"),
    ("chase_up", "16", SPONLY, "How far above the player's eyes the chase_active camera stands"),
    ("dev_overview", "0", N, "Shows the map from above, for overview pictures; 1 also prints the numbers of the picture; only with sv_cheats 1"),
    // Screen texts
    ("scr_connectmsg", "0", N, "Text that makes a black box in the lower half of the screen; the world covers it, so only r_norefresh 1 shows it"),
    ("scr_connectmsg1", "0", N, "Second text of the scr_connectmsg box; only its width counts"),
    ("scr_connectmsg2", "0", N, "Third text of the scr_connectmsg box; only its width counts"),
    ("scr_printspeed", "8", N, "Letters a second of a centre text after the last round"),
    ("showpause", "1", N, "Shows the PAUSED picture while the server is paused"),
    ("con_fastmode", "1", N, "Read by nobody in the original; no effect"),
    ("cl_skipvid", "0", N, "Skips the videos the original plays at the start; this client plays none, no effect"),
    // Keys and mouse
    ("con_shifttoggleconsole", "0", N, "1 lets toggleconsole's key work while shift is held"),
    ("sdl_double_click_time", "400", N, "Longest time in milliseconds between the two clicks of a double click"),
    ("sdl_double_click_size", "2", N, "How many pixels the mouse may move between the two clicks of a double click"),
    // Sound
    ("room_size", "0", N, "Reverb of the room: its size in seconds; room_type sets it"),
    ("room_refl", "0.7", N, "Reverb of the room: how much the walls throw back; room_type sets it"),
    ("room_rvblp", "1.0", N, "Reverb of the room: takes the high tones out; room_type sets it"),
    ("room_delay", "0", N, "Echo of the room: its delay in seconds; room_type sets it"),
    ("room_feedback", "0.2", N, "Echo of the room: how much is repeated; room_type sets it"),
    ("room_dlylp", "1.0", N, "Echo of the room: takes the high tones out; room_type sets it"),
    ("room_left", "0", N, "Delay of the left ear in seconds; room_type sets it"),
    ("room_lp", "0", N, "Takes the high tones out of everything; room_type sets it"),
    ("room_mod", "0", N, "Lets the loudness waver; room_type sets it"),
    ("snd_show", "0", SPONLY, "1 prints every sound that can be heard, with its two volumes, in every frame; only in a game with one place"),
    ("displaysoundlist", "0", N, "The original's game code reports its sound list for bots; no effect"),
    // Connection
    ("ip", "localhost", N, "The address the program listens on, for +ip on the command line"),
    ("port", "27015", N, "Port of a server of the original without hostport; no effect"),
    ("hostport", "0", N, "Port of a server of the original; no effect"),
    ("ip_hostport", "0", N, "Port of a server of the original, before hostport; no effect"),
    ("clientport", "27005", N, "The port the client sends from, for +clientport on the command line"),
    ("ip_clientport", "0", N, "The port the client sends from, before clientport"),
    ("multicastport", "27025", N, "Port for multicast in the original; no effect"),
    ("net_address", "", N, "The original writes its own address here; no effect"),
    ("ui_cmd_on_connect", "", N, "Command that runs once at the next connect"),
    ("disconcfgfile", "", ONE_COMMAND, "Config file that runs when the player's own server stops or changes the map"),
    ("sv_uploadmaxcount", "10", SERVER, "How many own files a player may send to the server"),
    ("cl_needinstanced", "0", N, "Baselines the original's client asks for; no effect"),
    ("cl_weaponlistfix", "0", N, "Read by the original in Half-Life only; no effect"),
    ("net_chokeloop", "0", N, "The original keeps the player's own server to the rate as well; no effect"),
    ("net_drawslider", "0", N, "A download bar that the original no longer draws; no effect"),
    // Output for programmers
    ("cl_shownet", "0", N, "The original prints what comes from the server; no effect"),
    ("cl_showmessages", "0", N, "The original prints the messages from the server; no effect"),
    ("cl_pmanstats", "0", N, "The original prints its particles; no effect"),
    ("cl_gg", "0", N, "The original writes the frame rate of a demo and quits; no effect"),
    ("net_log", "0", N, "Read by nobody in the original; no effect"),
    ("net_showdrop", "0", N, "The original prints lost packets; no effect"),
    ("net_showpackets", "0", N, "The original prints its packets; no effect"),
    ("host_killtime", "0", N, "The original quits when the server's clock gets there; no effect"),
    ("host_profile", "0", N, "The original prints the time its server takes; no effect"),
    ("host_speeds", "0", N, "The original prints the time of every part of a frame; no effect"),
    ("fs_lazy_precache", "0", N, "How the original reads its files; no effect"),
    ("fs_perf_warnings", "0", N, "The original prints slow files; no effect"),
    ("fs_precache_timings", "0", N, "The original prints how long files take; no effect"),
    ("fs_startup_timings", "0", N, "The original prints how long files take at the start; no effect"),
    // Condition Zero
    ("_sv_override_scientist_mdl", "", SPONLY, "Read by nobody in the original; no effect"),
    ("_tutor_message_repeats", "5", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_debug_level", "0", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_view_distance", "1000", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_bomb_viewable_check_interval", "0.5", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_look_distance", "200", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_look_angle", "10", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_examine_time", "0.5", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_message_minimum_display_time", "1", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_message_character_display_time_coefficient", "0.07", SERVER, "The tutor of Condition Zero; no effect"),
    ("_tutor_hint_interval_time", "10.0", SERVER, "The tutor of Condition Zero; no effect"),
];

/// Adds the cvars of this file.
pub fn register_original_cvars(reg: &mut CVarRegistry) {
    for (name, default, flags, description) in CVARS {
        reg.register(name, default, flags, description);
    }
}

// --- end of the table ---

/// What the original's renderer does before every picture of a game with more than one place
/// (hw.dll `0x102435a0`): it puts the settings back that would show too much. `cheats` is the
/// server's `sv_cheats`.
pub fn lock_for_multiplayer(reg: &mut CVarRegistry, cheats: bool) {
    fn put(reg: &mut CVarRegistry, name: &str, wrong: impl Fn(f32) -> bool, value: &str) {
        if wrong(reg.get_f32(name)) {
            reg.set(name, value);
        }
    }
    for name in [
        "r_lightmap",
        "gl_clear",
        "r_novis",
        "r_fullbright",
        "snd_show",
        "chase_active",
        "gl_monolights",
        "gl_wireframe",
    ] {
        put(reg, name, |v| v != 0.0, "0");
    }
    put(reg, "lambert", |v| v != 1.5, "1.5");
    put(reg, "r_dynamic", |v| v != 1.0, "1");
    put(reg, "gl_alphamin", |v| v != 0.25, "0.25");
    put(reg, "gl_max_size", |v| v < 255.0, "256");
    put(reg, "gl_polyoffset", |v| v < -0.001, "-0.001");
    put(reg, "gl_polyoffset", |v| v > 25.0, "25");
    put(reg, "gl_polyoffset", |v| v > 0.0 && v < 0.001, "0.001");
    if !cheats {
        put(reg, "r_drawentities", |v| v != 1.0, "1.0");
        put(reg, "r_shadows", |v| v != 0.0, "0.0");
    }
    put(reg, "lightgamma", |v| v < 1.8, "1.8");
}

/// Runs `ui_cmd_on_connect` when the player gets into a game, once: then it is 0 (GameUI.dll
/// `0x1002a8a0`).
pub fn run_connect_command(reg: &mut CVarRegistry) -> Vec<EngineAction> {
    let command: String = reg.get_str("ui_cmd_on_connect").chars().take(127).collect();
    if command.len() <= 2 {
        return Vec::new();
    }
    let actions = reg.execute_script(&command);
    reg.set("ui_cmd_on_connect", "0");
    actions
}

/// Runs `disconcfgfile` when the player's own server stops or changes the map (hw.dll
/// `0x1020e130`).
pub fn run_disconnect_config(reg: &mut CVarRegistry) -> Vec<EngineAction> {
    let file = reg.get_str("disconcfgfile").to_owned();
    if file.len() <= 2 {
        return Vec::new();
    }
    if reg.get_f32("developer") != 0.0 {
        reg.info("Executing disconnect config file");
    }
    reg.execute_script(&format!("exec {file}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CvarSetContext;

    #[test]
    fn every_cvar_is_registered_with_the_originals_default_and_lock() {
        let reg = CVarRegistry::new_with_defaults();
        for (name, default, flags, description) in CVARS {
            let cvar = reg.vars().get(name).expect(name);
            assert_eq!(cvar.value, default, "{name}");
            assert_eq!(cvar.flags, flags, "{name}");
            assert!(!description.is_empty(), "{name}");
        }
        // Read out of the running program.
        for (name, default, flags) in [
            ("r_dynamic", "1", CVarFlags::NONE),
            ("gl_wireframe", "0", CVarFlags::SPONLY),
            ("sv_uploadmaxcount", "10", CVarFlags::SERVER),
            ("room_refl", "0.7", CVarFlags::NONE),
        ] {
            let cvar = reg.vars().get(name).expect(name);
            assert_eq!(cvar.default_value, default, "{name}");
            assert_eq!(cvar.flags, flags, "{name}");
        }
    }

    #[test]
    fn an_old_autoexec_sends_nothing_to_the_server() {
        let mut reg = CVarRegistry::new_with_defaults();
        reg.set_forward_unknown(true);
        for (name, default, ..) in CVARS {
            let actions = reg.execute_script(&format!("{name} \"{default}\""));
            assert!(actions.is_empty(), "{name}: {actions:?}");
        }
    }

    #[test]
    fn a_game_with_more_places_puts_the_drawing_back() {
        let mut reg = CVarRegistry::new_with_defaults();
        let set = |reg: &mut CVarRegistry| {
            for (name, value) in [
                ("r_drawentities", "0"),
                ("r_dynamic", "0"),
                ("r_novis", "1"),
                ("gl_wireframe", "1"),
                ("chase_active", "1"),
                ("snd_show", "1"),
                ("r_norefresh", "1"),
                ("gl_polyoffset", "30"),
                ("lightgamma", "1"),
            ] {
                assert!(reg.set(name, value), "{name}");
            }
        };
        set(&mut reg);
        lock_for_multiplayer(&mut reg, true);
        let read = |reg: &CVarRegistry, name: &str| reg.get_str(name).to_owned();
        assert_eq!(read(&reg, "r_drawentities"), "0");
        assert_eq!(read(&reg, "r_dynamic"), "1");
        for name in ["r_novis", "gl_wireframe", "chase_active", "snd_show"] {
            assert_eq!(read(&reg, name), "0", "{name}");
        }
        assert_eq!(read(&reg, "r_norefresh"), "1");
        assert_eq!(read(&reg, "gl_polyoffset"), "25");
        assert_eq!(read(&reg, "lightgamma"), "1.8");
        lock_for_multiplayer(&mut reg, false);
        assert_eq!(read(&reg, "r_drawentities"), "1.0");
    }

    #[test]
    fn the_defaults_stay_as_they_are_in_a_game_with_more_places() {
        let mut reg = CVarRegistry::new_with_defaults();
        let before: Vec<_> = reg.vars().values().map(|v| v.value.clone()).collect();
        lock_for_multiplayer(&mut reg, false);
        let after: Vec<_> = reg.vars().values().map(|v| v.value.clone()).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn a_command_for_the_next_connect_runs_once() {
        let mut reg = CVarRegistry::new_with_defaults();
        assert!(run_connect_command(&mut reg).is_empty());
        reg.set("ui_cmd_on_connect", "volume 0.3; toggleconsole");
        assert_eq!(run_connect_command(&mut reg), [EngineAction::ToggleConsole]);
        assert_eq!(reg.get_str("volume"), "0.3");
        assert_eq!(reg.get_str("ui_cmd_on_connect"), "0");
        assert!(run_connect_command(&mut reg).is_empty());
    }

    #[test]
    fn the_disconnect_config_runs_every_time() {
        let mut reg = CVarRegistry::new_with_defaults();
        assert!(run_disconnect_config(&mut reg).is_empty());
        reg.set("disconcfgfile", "bye.cfg");
        for _ in 0..2 {
            assert_eq!(
                run_disconnect_config(&mut reg),
                [EngineAction::ExecFile("bye.cfg".into())]
            );
        }
    }

    #[test]
    fn shift_holds_back_the_key_of_the_console() {
        let mut reg = CVarRegistry::new_with_defaults();
        reg.bind("f3", "ToggleSomething");
        for (key, stops) in [("`", true), ("f3", true), ("w", false), ("nokey", false)] {
            assert_eq!(reg.shift_stops_key(key), stops, "{key}");
        }
        reg.set("con_shifttoggleconsole", "1");
        assert!(!reg.shift_stops_key("`"));
    }

    #[test]
    fn a_config_name_ends_where_a_second_command_would_begin() {
        let mut reg = CVarRegistry::new_with_defaults();
        let ctx = CvarSetContext::default();
        reg.set_with_context("disconcfgfile", "bye.cfg;quit", ctx)
            .expect("no lock");
        assert_eq!(reg.get_str("disconcfgfile"), "bye.cfg");
    }
}
