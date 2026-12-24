//! The console commands of the original that need the running game or its files, for both
//! clients. Addresses are of `hw.dll`.

use cs_assets::hpak_console::{self, Digest};
use cs_clientcore::console_dumps;
use cs_cvar::CVarRegistry;
use cs_proto48::crypto::{md5_digest, md5_digest_hex};

use crate::audio::wav::decode_wav;

const DIGEST: Digest = Digest {
    of: md5_digest,
    hex: md5_digest_hex,
};

/// What the commands ask of the client that runs them.
pub struct ConsoleHost<'a> {
    /// The map in play, without folder and extension.
    pub map: Option<&'a str>,
    /// A server runs in this program.
    pub local_server: bool,
    /// The player limit of the server played on, 0 without one.
    pub max_clients: u8,
    /// A file of the game folder.
    pub read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

/// The line to print and the files of the game folder to write (`None`: to remove).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HostAnswer {
    pub text: String,
    pub writes: Vec<(String, Option<Vec<u8>>)>,
}

/// Why `timerefresh` does not start (0x10246700).
pub fn time_refresh_refusal(cvars: &CVarRegistry, map: Option<&str>) -> Option<&'static str> {
    if map.is_none() {
        Some("No map loaded")
    } else if cvars.get_f32("sv_cheats") == 0.0 {
        Some("sv_cheats not enabled")
    } else {
        None
    }
}

/// Runs `command` when it is one of those that both clients answer alike.
pub fn answer(
    cvars: &mut CVarRegistry,
    command: &str,
    args: &[String],
    host: &ConsoleHost<'_>,
) -> Option<HostAnswer> {
    let mut writes = Vec::new();
    let text = match command {
        // 0x101cf040, 0x101cc850, 0x101d07f0. No game is saved, so a local one answers as
        // the original's multiplayer game.
        "save" | "autosave" => if host.local_server {
            "Can't save multiplayer games."
        } else {
            "Not playing a local game."
        }
        .to_string(),
        "load" => load(args),
        "maxplayers" => max_players(cvars, args, host),
        // 0x10245ba0. The six faces are not written.
        "envmap" => {
            if host.map.is_none() {
                "No map loaded".to_string()
            } else if cvars.get_f32("gl_envmapsize") <= 0.0 {
                "Invalid gl_envmapsize value".to_string()
            } else {
                String::new()
            }
        }
        // 0x10237f00
        "flush" => if host.max_clients > 1 && cvars.get_f32("sv_cheats") == 0.0 {
            "Server must enable sv_cheats to activate the flush command in multiplayer games."
        } else {
            ""
        }
        .to_string(),
        // 0x101ee9d0
        "pointfile" => host.map.map_or_else(String::new, |map| {
            let file = (host.read)(&format!("maps/{map}.pts"));
            let text = file.as_deref().map(String::from_utf8_lossy);
            console_dumps::point_file(map, text.as_deref())
        }),
        // 0x1019c730
        "waveplaylen" => {
            let name = args.first().map_or("", String::as_str);
            console_dumps::wave_length(name, wave_milliseconds(name, host))
        }
        "hpklist" | "hpkval" | "hpkremove" | "hpkextract" => hpk(command, args, host, &mut writes),
        _ => return None,
    };
    Some(HostAnswer { text, writes })
}

/// 0x101cdd00, 0x101cd8d0: there is no saved game to open.
fn load(args: &[String]) -> String {
    const FAILED: &str = "Error loading saved game";
    let [name] = args else {
        return "load <savename> : load a game".to_string();
    };
    if name.contains("..") {
        return format!("Relative pathnames are not allowed.\n{FAILED}");
    }
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let path = match file.rsplit_once('.') {
        _ if name.is_empty() => return FAILED.to_string(),
        Some((_, ext)) if !ext.eq_ignore_ascii_case("sav") => return FAILED.to_string(),
        Some(_) => format!("SAVE/{name}"),
        None => format!("SAVE/{name}.sav"),
    };
    format!("Loading game from {}...\n{FAILED}", path.replace('/', "\\"))
}

/// 0x101dd710
fn max_players(cvars: &mut CVarRegistry, args: &[String], host: &ConsoleHost<'_>) -> String {
    let [wanted] = args else {
        let now = if host.local_server {
            host.max_clients
        } else {
            cvars.max_players().unwrap_or(1)
        };
        return format!("\"maxplayers\" is \"{now}\"");
    };
    if host.local_server {
        return "maxplayers cannot be changed while a server is running.".to_string();
    }
    let wanted = cs_cvar::parser::atoi(wanted);
    let set = wanted.clamp(1, 32) as u8;
    cvars.set_max_players(set);
    if wanted > 32 {
        format!("\"maxplayers\" set to \"{set}\"")
    } else {
        String::new()
    }
}

fn wave_milliseconds(name: &str, host: &ConsoleHost<'_>) -> Option<u64> {
    if !crate::demo_files::is_local_name(name) {
        return None;
    }
    let wave = decode_wav(&(host.read)(name)?).ok()?;
    let per_second = u64::from(wave.sample_rate) * u64::from(wave.channels);
    (wave.samples.len() as u64 * 1000).checked_div(per_second)
}

fn hpk(
    command: &str,
    args: &[String],
    host: &ConsoleHost<'_>,
    writes: &mut Vec<(String, Option<Vec<u8>>)>,
) -> String {
    let usage = match (command, args.len()) {
        ("hpkval", n) if n != 1 => Some("Usage:  hpkval hpkname"),
        ("hpkremove", n) if n != 2 => Some("Usage:  hpkremove <hpk> <index>"),
        ("hpkextract", n) if n != 2 => Some("Usage:  hpkextract hpkname [all | single index]"),
        _ => None,
    };
    if let Some(usage) = usage {
        return usage.to_string();
    }
    let raw = args.first().map_or("", String::as_str);
    let Some(name) = hpak_console::file_name(raw) else {
        return format!("Invalid HPAK name: {raw}");
    };
    let bytes = (host.read)(&name);
    let second = args.get(1).map_or("", String::as_str);
    match command {
        "hpklist" => hpak_console::list(&name, bytes.as_deref(), DIGEST),
        "hpkval" => hpak_console::validate(&name, bytes.as_deref(), DIGEST),
        "hpkremove" => {
            let index = cs_cvar::parser::atoi(second);
            let removal = hpak_console::remove(&name, index, bytes.as_deref());
            if let Some(file) = removal.file {
                writes.push((name, file));
            }
            removal.text
        }
        _ => {
            let (text, files) = hpak_console::extract(&name, second, bytes.as_deref());
            writes.extend(
                files
                    .into_iter()
                    .map(|(file, data)| (format!("hpklmps/{file}"), Some(data))),
            );
            text
        }
    }
}

/// Puts the files of an answer into the game folder `dir`.
pub fn write_files(
    dir: &std::path::Path,
    writes: &[(String, Option<Vec<u8>>)],
) -> Result<(), String> {
    for (name, data) in writes {
        let path = dir.join(name);
        let done = match data {
            Some(data) => path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, data)),
            None => std::fs::remove_file(&path),
        };
        done.map_err(|e| format!("ERROR: couldn't create {name}. ({e})"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(cvars: &mut CVarRegistry, line: &str, local: bool, map: Option<&str>) -> String {
        let mut words = line.split(' ').map(str::to_string);
        let command = words.next().unwrap();
        let args: Vec<String> = words.collect();
        let host = ConsoleHost {
            map,
            local_server: local,
            max_clients: if local { 16 } else { 32 },
            read: &|_| None,
        };
        answer(cvars, &command, &args, &host).expect(line).text
    }

    #[test]
    fn a_client_of_a_foreign_server_answers_as_the_original_did() {
        let mut cvars = CVarRegistry::default();
        for (line, text) in [
            ("save", "Not playing a local game."),
            ("autosave", "Not playing a local game."),
            ("load", "load <savename> : load a game"),
            (
                "load quick",
                "Loading game from SAVE\\quick.sav...\nError loading saved game",
            ),
            ("maxplayers", "\"maxplayers\" is \"1\""),
            ("maxplayers 5", ""),
            ("maxplayers", "\"maxplayers\" is \"5\""),
            ("maxplayers 99", "\"maxplayers\" set to \"32\""),
            ("envmap zz", "Invalid gl_envmapsize value"),
            (
                "flush",
                "Server must enable sv_cheats to activate the flush command in multiplayer games.",
            ),
            ("pointfile", "couldn't open maps\\de_dust2.pts"),
            (
                "waveplaylen misc/talk.wav",
                "Unable to read misc/talk.wav, file may be missing or incorrectly formatted.",
            ),
            (
                "hpklist",
                "Contents for .hpk.\nERROR: couldn't open .hpk.\n",
            ),
            ("hpkval", "Usage:  hpkval hpkname"),
            ("hpkremove", "Usage:  hpkremove <hpk> <index>"),
            (
                "hpkextract",
                "Usage:  hpkextract hpkname [all | single index]",
            ),
            ("hpklist ../x", "Invalid HPAK name: ../x"),
        ] {
            assert_eq!(
                ask(&mut cvars, line, false, Some("de_dust2")),
                text,
                "{line}"
            );
        }
    }

    #[test]
    fn a_local_server_has_its_own_answers() {
        let mut cvars = CVarRegistry::default();
        for (line, text) in [
            ("save", "Can't save multiplayer games."),
            ("maxplayers", "\"maxplayers\" is \"16\""),
            (
                "maxplayers 5",
                "maxplayers cannot be changed while a server is running.",
            ),
        ] {
            assert_eq!(
                ask(&mut cvars, line, true, Some("de_dust2")),
                text,
                "{line}"
            );
        }
        assert_eq!(cvars.max_players(), None);
        assert_eq!(ask(&mut cvars, "envmap", true, None), "No map loaded");
        assert_eq!(ask(&mut cvars, "pointfile", true, None), "");
        assert_eq!(time_refresh_refusal(&cvars, None), Some("No map loaded"));
        assert_eq!(
            time_refresh_refusal(&cvars, Some("de_dust2")),
            Some("sv_cheats not enabled")
        );
        cvars.set("sv_cheats", "1");
        assert_eq!(time_refresh_refusal(&cvars, Some("de_dust2")), None);
    }

    #[test]
    fn the_files_of_an_answer_are_written_and_removed() {
        let dir = std::env::temp_dir().join(format!("cs16-host-{}", std::process::id()));
        let lump = "hpklmps/lmp0000.wad".to_string();
        write_files(&dir, &[(lump.clone(), Some(b"abc".to_vec()))]).unwrap();
        assert_eq!(std::fs::read(dir.join(&lump)).unwrap(), b"abc");
        write_files(&dir, &[(lump.clone(), None)]).unwrap();
        assert!(!dir.join(&lump).exists());
        assert!(
            write_files(&dir, &[(lump.clone(), None)])
                .unwrap_err()
                .starts_with("ERROR: couldn't create hpklmps/lmp0000.wad.")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_wave_file_has_its_length_and_a_leak_file_its_points() {
        let mut cvars = CVarRegistry::default();
        let wave = crate::audio::wav::encode_test_wav_pcm16(1000, 1, &[0; 250], None, None);
        let read = |name: &str| match name {
            "sound/a.wav" => Some(wave.clone()),
            "maps/x.pts" => Some(b"1 2 3\n4 5 6\n".to_vec()),
            _ => None,
        };
        let host = ConsoleHost {
            map: Some("x"),
            local_server: false,
            max_clients: 0,
            read: &read,
        };
        let mut text = |command: &str, args: &[&str]| {
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            answer(&mut cvars, command, &args, &host).unwrap().text
        };
        assert_eq!(
            text("waveplaylen", &["sound/a.wav"]),
            "Play time is approximately 250ms"
        );
        assert_eq!(
            text("pointfile", &[]),
            "Reading maps\\x.pts...\n2 points read"
        );
    }
}
