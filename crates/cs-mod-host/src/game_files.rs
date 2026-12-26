//! What plugins may read of the folders of the game: maps, lists, sprites and the like. Nothing
//! that can hold a password or the address of a player, and nothing outside of the folders.

use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cs_mod_api::services::split_quoted_tokens;

use crate::plugin_files::{
    MAX_READ, Result, failed, find_below, look, names_in, read_bytes, size_and_time, text_of,
};

/// The kinds of files that may be read. Configuration (`.cfg`, `.rc`), databases and logs are not
/// among them.
const PICTURES_AND_THE_LIKE: [&str; 9] = [
    "bmp", "bsp", "mdl", "mp3", "nav", "spr", "tga", "wad", "wav",
];
const TEXTS: [&str; 10] = [
    "gam", "inf", "ini", "lst", "pts", "res", "sc", "txt", "way", "wpt",
];
/// The folders of the game's own things, and those of them with texts that go with a map or the
/// screen. The names there are those of maps, models and sounds.
const OF_THE_GAME: [&str; 7] = [
    "gfx",
    "maps",
    "models",
    "overviews",
    "resource",
    "sound",
    "sprites",
];
const WITH_TEXTS: [&str; 3] = ["maps", "overviews", "resource"];
/// Elsewhere a name with one of these in it is private, of a file or a folder: where servers keep
/// the passwords of admins and players, and copies of that under other names.
const PRIVATE: [&str; 14] = [
    "account", "admin", "apikey", "ban", "condump", "pass", "pwd", "rcon", "secret", "server",
    "sql", "token", "user", "vault",
];
/// The configurations of a server, whatever their kind is.
const PRIVATE_FILES: [&str; 7] = [
    "amxx", "autoexec", "cfg", "config", "cvar", "listid", "listip",
];
/// What the server and other plugins keep: chat, addresses, ids of players.
const PRIVATE_FOLDERS: [&str; 5] = ["data", "demos", "logs", "mods", "plugins"];

/// Settings and commands that hold a secret or the address of a player, whatever cvars there are.
const SECRETS: [&str; 5] = [
    "addip",
    "amx_sql_pass",
    "banid",
    "rcon_password",
    "sv_password",
];
/// So much of each line of a text is looked at.
const MOST_OF_LINE: u64 = 1024;

/// The most names of one folder that are given.
const MAX_NAMES: usize = 4000;
/// How many texts are remembered.
const MAX_LOOKED_AT: usize = 512;

/// Why a plugin does not get at a file or folder, by its name. What a text says is looked at as
/// well, see [`has_secrets`].
fn refused(path: &str, is_folder: bool) -> Option<&'static str> {
    // Other letters could stand for these on some disks, and `~` is in the short names of Windows.
    if !path.is_ascii() || path.contains('~') {
        return Some("names have only ASCII letters here, and no ~");
    }
    let path = path.to_ascii_lowercase();
    let parts: Vec<&str> = path.split('/').collect();
    let (name, folders) = parts.split_last()?;
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    if !is_folder && !PICTURES_AND_THE_LIKE.contains(&kind) && !TEXTS.contains(&kind) {
        return Some("plugins do not read files of this kind");
    }
    if OF_THE_GAME.contains(&parts[0]) && (is_folder || !folders.is_empty()) {
        let texts = WITH_TEXTS.contains(&parts[0]) && matches!(kind, "res" | "txt");
        if is_folder || kind == "res" || texts || PICTURES_AND_THE_LIKE.contains(&kind) {
            return None;
        }
    }
    let has = |name: &str, words: &[&str]| words.iter().any(|word| name.contains(word));
    let folders = if is_folder { &parts[..] } else { folders };
    if folders
        .iter()
        .any(|f| has(f, &PRIVATE) || has(f, &PRIVATE_FOLDERS))
    {
        return Some("this folder is private");
    }
    let rc = name.split('.').any(|part| part == "rc");
    // The textures of a map lie beside the lists: `de_vault.wad`.
    let is_text = !is_folder && TEXTS.contains(&kind);
    let secret = is_text && (rc || has(name, &PRIVATE) || has(name, &PRIVATE_FILES));
    secret.then_some("it may hold passwords")
}

/// Whether a text has a line that sets a secret (`is_password` knows the cvars that hold one), or
/// that lists an admin as in `users.ini` and `admins.toml`. A sentence about passwords is none.
fn has_secrets(at: &Path, is_password: &dyn Fn(&str) -> bool) -> std::io::Result<bool> {
    let mut file = BufReader::new(File::open(at)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        (&mut file)
            .take(MOST_OF_LINE)
            .read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(false);
        }
        if line.last() != Some(&b'\n') {
            file.skip_until(b'\n')?;
        }
        // Without zeros and marks a text in UTF-16 is one of these, too.
        line.retain(|b| !matches!(b, 0 | 0xfe | 0xff));
        let text = String::from_utf8_lossy(&line).to_ascii_lowercase();
        // Comments as well: who takes a line out leaves the password in it.
        let marks = |c: char| c.is_whitespace() || matches!(c, ';' | '/' | '#' | '\u{feff}');
        let text = text.trim_start_matches(marks);
        if sets_secret(text, is_password) || lists_admin(text) {
            return Ok(true);
        }
    }
}

fn sets_secret(line: &str, is_password: &dyn Fn(&str) -> bool) -> bool {
    let words = split_quoted_tokens(line);
    let set = |word: &&String| matches!(word.as_str(), "set" | "seta" | "setinfo");
    let mut words = words.iter().skip_while(set);
    let (Some(name), Some(value)) = (words.next(), words.next()) else {
        return false;
    };
    // `password` is a cvar, too, but the first word of many a sentence.
    let is_secret = SECRETS.contains(&name.as_str()) || (name != "password" && is_password(name));
    is_secret && !value.is_empty()
}

fn lists_admin(line: &str) -> bool {
    let id = line.trim_start_matches('"');
    let rest = ["steam_", "valve_", "[u:1:"].map(|start| id.strip_prefix(start));
    let is_id = rest
        .into_iter()
        .flatten()
        .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    // Each letter once, as somebody writes flags.
    let are_flags = |word: &String, all: &str| {
        let once = |(i, c): (usize, char)| all.contains(c) && !word[..i].contains(c);
        !word.is_empty() && word.char_indices().all(once)
    };
    let words = split_quoted_tokens(line);
    (is_id && words.len() > 1)
        || line.starts_with("[[admin")
        // A name, a password and two kinds of flags, each in quotes.
        || (line.matches('"').count() >= 8
            && words.len() >= 4
            && are_flags(&words[2], "abcdefghijklmnopqrstuvwxyz")
            && are_flags(&words[3], "abcdek"))
}

/// A text as it was when it was looked at: its size and time.
type Text = (PathBuf, u64, i64);

/// The texts that were looked at, and whether they have passwords.
static LOOKED_AT: Mutex<Vec<(Text, bool)>> = Mutex::new(Vec::new());

/// [`find`] for a file whose content is given.
fn open(
    dirs: &[PathBuf],
    path: &str,
    is_password: &dyn Fn(&str) -> bool,
) -> Result<Option<(PathBuf, Metadata)>> {
    let Some((at, meta)) = find(dirs, path, false)? else {
        return Ok(None);
    };
    let kind = path
        .rsplit_once('.')
        .map(|(_, kind)| kind.to_ascii_lowercase());
    if !kind.is_some_and(|kind| TEXTS.contains(&kind.as_str())) {
        return Ok(Some((at, meta)));
    }
    let (bytes, time) = size_and_time(&meta);
    let this = (at.clone(), bytes, time);
    let known = || LOOKED_AT.lock().unwrap_or_else(|e| e.into_inner());
    let verdict = known().iter().find(|t| t.0 == this).map(|t| t.1);
    let private = match verdict {
        Some(private) => private,
        None => {
            let private = has_secrets(&at, is_password).map_err(|e| failed(path, "read", &e))?;
            let mut known = known();
            if known.len() >= MAX_LOOKED_AT {
                known.remove(0);
            }
            known.push((this, private));
            private
        }
    };
    if private {
        return Err(format!("`{path}` cannot be read: it holds passwords"));
    }
    Ok(Some((at, meta)))
}

/// Whether the disk, too, has the file in this folder of the game, under a name that may be read.
fn is_what_it_seems(dir: &Path, at: &Path, folder: bool) -> bool {
    let (Ok(dir), Ok(at)) = (dir.canonicalize(), at.canonicalize()) else {
        return false;
    };
    let Ok(rest) = at.strip_prefix(dir) else {
        return false;
    };
    let names = rest.iter().map(|name| name.to_str());
    let names: Option<Vec<&str>> = names.collect();
    names.is_some_and(|names| refused(&names.join("/"), folder).is_none())
}

/// The first of the folders of the game that has `path`.
fn find(dirs: &[PathBuf], path: &str, folder: bool) -> Result<Option<(PathBuf, Metadata)>> {
    if let Some(why) = refused(path, folder) {
        return Err(format!("`{path}` cannot be read: {why}"));
    }
    for dir in dirs {
        if let (at, Some(meta)) = find_below(dir.clone(), path)?
            && meta.is_dir() == folder
        {
            if !is_what_it_seems(dir, &at, folder) {
                return Err(format!("`{path}` cannot be read: it leads elsewhere"));
            }
            return Ok(Some((at, meta)));
        }
    }
    Ok(None)
}

/// The text of a file from the byte `from` on, `None` if there is no such file. At most `most`
/// bytes, ending with a whole letter.
pub(crate) fn read(
    dirs: &[PathBuf],
    path: &str,
    from: u64,
    most: Option<u64>,
    is_password: &dyn Fn(&str) -> bool,
) -> Result<Option<String>> {
    let Some((at, meta)) = open(dirs, path, is_password)? else {
        return Ok(None);
    };
    let bytes = read_bytes(&at, path, &meta, from, most, MAX_READ)?;
    text_of(bytes, path, from, meta.len()).map(Some)
}

/// The bytes of a file from the byte `from` on, at most `most` and never more than `limit`; `None`
/// if there is no such file.
pub(crate) fn read_raw(
    dirs: &[PathBuf],
    path: &str,
    from: u64,
    most: Option<u64>,
    limit: u64,
    is_password: &dyn Fn(&str) -> bool,
) -> Result<Option<Vec<u8>>> {
    let Some((at, meta)) = open(dirs, path, is_password)? else {
        return Ok(None);
    };
    read_bytes(&at, path, &meta, from, most, limit).map(Some)
}

/// The names in a folder in their order, from all folders of the game that have it; those of
/// folders with a `/` behind. `None` without such a folder.
pub(crate) fn list(dirs: &[PathBuf], path: &str) -> Result<Option<Vec<String>>> {
    let mut names: Option<Vec<String>> = None;
    for dir in dirs {
        let one = std::slice::from_ref(dir);
        let at = match path {
            "" => look(dir, path)?.map(|_| dir.clone()),
            _ => find(one, path, true)?.map(|(at, _)| at),
        };
        if let Some(at) = at {
            names.get_or_insert_default().extend(names_in(&at, path)?);
        }
    }
    Ok(names.map(|mut names| {
        names.retain(|name| {
            let whole = match path.trim_end_matches('/') {
                "" => name.clone(),
                folder => format!("{folder}/{name}"),
            };
            match whole.strip_suffix('/') {
                Some(folder) => refused(folder, true).is_none(),
                None => refused(&whole, false).is_none(),
            }
        });
        names.sort();
        names.dedup();
        names.truncate(MAX_NAMES);
        names
    }))
}

/// How large a file is and when it was written, in seconds since 1970.
pub(crate) fn info(dirs: &[PathBuf], path: &str) -> Result<Option<(u64, i64)>> {
    Ok(find(dirs, path, false)?.map(|(_, meta)| size_and_time(&meta)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn read(dirs: &[PathBuf], path: &str) -> Result<Option<String>> {
        super::read(dirs, path, 0, None, &|cvar| cvar == "my_secret")
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn game(name: &str) -> (Folder, [PathBuf; 2]) {
        let name = format!("game-files-{name}-{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = fs::remove_dir_all(&folder.0);
        let dirs = ["cstrike", "valve"].map(|d| folder.0.join(d));
        for file in [
            "cstrike/maps/de_dust2.bsp",
            "cstrike/maps/de_dust2.txt",
            "cstrike/mapcycle.txt",
            "cstrike/server.cfg",
            "cstrike/valve.rc",
            "cstrike/logs/L1226000.txt",
            "cstrike/addons/amxmodx/configs/users.ini",
            "cstrike/addons/amxmodx/configs/maps.ini",
            "cstrike/addons/amxmodx/configs/sql.ini",
            "cstrike/addons/amxmodx/configs/admins.ini",
            "cstrike/configs/admins/list.txt",
            "cstrike/rcon_log.txt",
            "cstrike/condump000.txt",
            "cstrike/server_backup.cfg",
            "cstrike/addons/amxmodx/data/vault.ini",
            "valve/maps/c1a0.bsp",
            "valve/mapcycle.txt",
            "secret.txt",
        ] {
            let at = folder.0.join(file);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, file).unwrap();
        }
        (folder, dirs)
    }

    #[test]
    fn the_first_folder_with_the_file_gives_it() {
        let (_folder, dirs) = game("read");
        let read = |path: &str| read(&dirs, path).unwrap();
        assert_eq!(
            read("mapcycle.txt").as_deref(),
            Some("cstrike/mapcycle.txt")
        );
        assert_eq!(
            read("maps/c1a0.bsp").as_deref(),
            Some("valve/maps/c1a0.bsp")
        );
        assert_eq!(read("maps/nowhere.txt"), None);
        assert_eq!(
            read("addons/amxmodx/configs/maps.ini").map(|t| t.len()),
            Some(39)
        );
        assert_eq!(info(&dirs, "maps/c1a0.bsp").unwrap().map(|i| i.0), Some(19));
        assert_eq!(info(&dirs, "maps/nowhere.bsp").unwrap(), None);
    }

    #[test]
    fn folders_of_the_game_are_listed_together_without_what_is_private() {
        let (_folder, dirs) = game("list");
        let list = |path: &str| list(&dirs, path).unwrap();
        fs::create_dir_all(dirs[0].join("sound/admin")).unwrap();
        fs::write(dirs[0].join("maps/de_vault.bsp"), "").unwrap();
        assert_eq!(list("sound").unwrap(), ["admin/"]);
        let maps = ["c1a0.bsp", "de_dust2.bsp", "de_dust2.txt", "de_vault.bsp"];
        assert_eq!(list("maps").unwrap(), maps);
        assert_eq!(
            list("").unwrap(),
            ["addons/", "configs/", "mapcycle.txt", "maps/", "sound/"]
        );
        assert_eq!(list("configs").unwrap(), [""; 0]);
        assert_eq!(list("addons/amxmodx/configs").unwrap(), ["maps.ini"]);
        assert_eq!(list("nowhere"), None);
    }

    #[test]
    fn nothing_private_is_read() {
        let (folder, dirs) = game("private");
        let absolute = folder.0.join("secret.txt");
        for path in [
            "server.cfg",
            "SERVER.CFG",
            "server.cfg.",
            "server.cfg ",
            "server.cfg::$DATA",
            "server.cfg:x.txt",
            "SERVER~1.TXT",
            "maps/../server.cfg",
            "valve.rc",
            "config",
            "addons/amxmodx/configs/users.ini",
            "addons/amxmodx/configs/Users.INI",
            "addons\\amxmodx\\configs\\users.ini",
            "addons/amxmodx/configs/users.ini.txt",
            "addons/amxmodx/configs/users_old.ini",
            "addons/amxmodx/configs/users-backup.ini",
            "addons/amxmodx/configs/my_users.lst",
            "addons/amxmodx/configs/copy of Users.txt",
            "server.cfg.txt",
            "server_old.txt",
            "Server (2).ini",
            "autoexec.txt",
            "config.ini",
            "valve.rc.txt",
            "rcon.txt",
            "pwd.ini",
            "bans.txt",
            "addons/amxmodx/configs/u\u{17f}ers.ini",
            "addons/amxmodx/configs/sql.ini",
            "addons/amxmodx/configs/admins.ini",
            "addons/amxmodx/configs/Admins.INI",
            "configs/admins/list.txt",
            "Configs/ADMINS/list.txt",
            "rcon_log.txt",
            "condump000.txt",
            "server_backup.cfg",
            "maps/../maps/de_dust2.txt",
            "maps/nul",
            "maps/con.txt",
            "addons/amxmodx/data/vault.ini",
            "logs/L1226000.txt",
            "Logs/L1226000.txt",
            "../secret.txt",
            "maps/../../secret.txt",
            "..\\secret.txt",
            "./mapcycle.txt",
            "/etc/passwd",
            "C:/a.txt",
            "C:a.txt",
            "//server/share/a.txt",
            "",
            absolute.to_str().unwrap(),
            &absolute.to_str().unwrap().replace('\\', "/"),
        ] {
            assert!(read(&dirs, path).is_err(), "{path:?}");
            assert!(info(&dirs, path).is_err(), "{path:?}");
        }
        for path in ["motd.txt", "titles.txt", "maps/de_dust2.nav"] {
            assert_eq!(read(&dirs, path), Ok(None), "{path:?}");
        }
        for path in ["logs", "..", "maps/..", "addons/amxmodx/data", "/", "C:"] {
            assert!(list(&dirs, path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn names_say_what_is_private() {
        for path in [
            "old_server.txt",
            "Copy of server.txt",
            "my_server.txt",
            "1server.txt",
            "_server.txt",
            "servercfg.txt",
            "cfg_server.txt",
            "backup config.txt",
            "amxx.txt",
            "amxx.ini",
            "addons/amxmodx/configs/cvars.ini",
            "user.ini",
            "user_old.ini",
            "amx_user.txt",
            "banlist.txt",
            "ban.ini",
            "listip.txt",
            "myadmins/a.txt",
            "users/a.txt",
            "logs_old/a.txt",
            "logs2/a.txt",
            "data_old/a.txt",
            "maps/server.cfg",
            "maps/users.ini",
            "maps/admins/a.ini",
            "sprites/users.txt",
            "server.wad.txt",
            "logs/server.bmp",
            "maps.cfg",
            "maps",
        ] {
            assert!(refused(path, false).is_some(), "{path}");
        }
        for path in [
            "maps/de_vault.bsp",
            "maps/cs_bansko.txt",
            "maps/cs_bansko.res",
            "maps/server_room.bsp",
            "maps/server.nav",
            "maps/de_overpass.bsp",
            "maps/de_pass.nav",
            "models/vault_door.mdl",
            "models/player/admin/admin.mdl",
            "sound/admin/hello.wav",
            "sprites/bank.spr",
            "sprites/weapon_ak47.txt",
            "gfx/env/serverw.tga",
            "overviews/de_vault.txt",
            "resource/UserMenu.res",
            "de_vault.wad",
            "cs_bansko.wad",
            "de_overpass.wad",
            "mapcycle.txt",
            "motd.txt",
            "liblist.gam",
            "addons/amxmodx/configs/maps.ini",
            "addons/amxmodx/configs/maps/de_dust2.ini",
        ] {
            assert_eq!(refused(path, false), None, "{path}");
        }
        for (path, private) in [
            ("sound/admin", false),
            ("models/player", false),
            ("maps", false),
            ("addons/amxmodx/configs", false),
            ("logs_old", true),
            ("logs2", true),
            ("data_old", true),
            ("myadmins", true),
            ("addons/amxmodx/plugins", true),
        ] {
            assert_eq!(refused(path, true).is_some(), private, "{path}");
        }
    }

    #[test]
    fn what_a_text_says_counts_too() {
        let (_folder, dirs) = game("content");
        for (text, private) in [
            ("hostname \"x\"\nrcon_password \"abc\"", true),
            ("  \"RCON_PASSWORD\"   abc", true),
            ("// rcon_password abc", true),
            ("set rcon_password abc", true),
            ("amx_sql_pass \"abc\"", true),
            ("banid 0.0 STEAM_0:0:7", true),
            ("addip 0.0 10.0.0.1", true),
            ("Ask an admin for the password on our Discord.", false),
            ("password is on our Discord", false),
            ("// All about rcon_password and sv_password", false),
            ("my_secret 5", true),
            ("rcon_password \"\"", false),
            ("The cvar rcon_password", false),
            ("\"STEAM_0:0:123456\" \"\" \"abcd\" \"ce\"", true),
            ("; \"STEAM_0:0:123456\" \"\" \"abcd\" \"ce\"", true),
            ("STEAM_0:0:123456 abcd", true),
            ("\"loopback\" \"\" \"abcdefghijklmnopqrstu\" \"de\"", true),
            ("\"Buying\" can only be done here", false),
            ("[[admin]]\nauth = \"Ann\"", true),
            ("The password is on our page", false),
            ("[U:1:5] abc", true),
            (
                "\"My Name\" \"my password\" \"abcdefghijklmnopqrstu\" \"a\"",
                true,
            ),
            ("STEAM_0:0:123456\nSTEAM_0:0:7", false),
            ("de_dust2\nde_vault", false),
            ("\"Rifle\" \"2500\" \"shop\" \"guns\"", false),
            ("\"wide\" \"640\" // \"tall\" \"480\"", false),
        ] {
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let marked = [b"\xff\xfe", &wide[..]].concat();
            let ways = [
                ("list.txt", text.as_bytes()),
                ("maps/wide.txt", &wide),
                ("marked.txt", &marked),
            ];
            for (at, bytes) in ways {
                fs::write(dirs[0].join(at), bytes).unwrap();
                LOOKED_AT.lock().unwrap().clear();
                let raw = read_raw(&dirs, at, 0, None, MAX_READ, &|cvar| cvar == "my_secret");
                assert_eq!(raw.is_err(), private, "{at}: {text}");
            }
        }
        // What was harmless is looked at again when it has changed.
        fs::write(dirs[0].join("list.txt"), "de_dust2").unwrap();
        assert!(read(&dirs, "list.txt").is_ok());
        assert!(read(&dirs, "list.txt").is_ok());
        fs::write(dirs[0].join("list.txt"), "sv_password abc").unwrap();
        assert!(read(&dirs, "list.txt").is_err());
    }

    fn of_the_server(name: &str) -> bool {
        thread_local!(static ALL: cs_cvar::CVarRegistry = cs_cvar::CVarRegistry::new_with_defaults());
        let flags = ALL.with(|all| all.get(name).map(|cvar| cvar.flags));
        flags.is_some_and(|flags| flags.contains(cs_cvar::CVarFlags::PROTECTED))
    }

    #[test]
    fn a_sentence_with_a_cvar_of_the_server_is_no_secret() {
        let (_folder, dirs) = game("sentence");
        assert!(of_the_server("password") && of_the_server("rcon_password"));
        for (text, private) in [
            ("Ask an admin for the password on our Discord.", false),
            ("password: ask an admin", false),
            ("\"GameUI_Password\" \"Password\"", false),
            ("  \"sv_password\" \"abc\"", true),
        ] {
            fs::write(dirs[0].join("motd.txt"), format!("Hello\r\n{text}\r\n")).unwrap();
            LOOKED_AT.lock().unwrap().clear();
            let read = super::read(&dirs, "motd.txt", 0, None, &of_the_server);
            assert_eq!(read.is_err(), private, "{text}");
        }
    }

    #[test]
    fn a_large_text_is_read_in_pieces() {
        let (_folder, dirs) = game("large");
        let is_password = |_: &str| false;
        let line = "de_dust2 is a map\n";
        let mut text = line.repeat((5 << 20) / line.len());
        let at = dirs[0].join("large.txt");
        fs::write(&at, &text).unwrap();
        let read = |from, most| super::read(&dirs, "large.txt", from, most, &is_password);
        let raw = |limit| read_raw(&dirs, "large.txt", 0, None, limit, &is_password);
        assert_eq!(read(4500 * 18, Some(18)).unwrap().as_deref(), Some(line));
        assert!(read(0, None).unwrap_err().contains("larger than 4 MB"));
        assert_eq!(raw(64 << 20).unwrap().unwrap().len(), text.len());
        // The last line counts as the first one does, also behind a very long one.
        text.push_str(&"x".repeat(5000));
        text.push_str("\nrcon_password abc");
        fs::write(&at, &text).unwrap();
        assert!(read(0, Some(18)).is_err());
        assert!(raw(64 << 20).is_err());
    }

    /// With `CS16_GAMEDIR`: what comes with the game stays readable.
    #[test]
    fn the_texts_of_the_game_are_no_secrets() {
        let Some(dir) = std::env::var_os("CS16_GAMEDIR") else {
            return;
        };
        let dirs = ["cstrike", "valve"].map(|d| PathBuf::from(&dir).join(d));
        let (mut folders, mut seen) = (vec![String::new()], 0);
        while let Some(folder) = folders.pop() {
            for name in super::list(&dirs, folder.trim_end_matches('/'))
                .unwrap()
                .unwrap_or_default()
            {
                let path = format!("{folder}{name}");
                if path.ends_with('/') {
                    folders.push(path);
                } else if TEXTS.iter().any(|kind| path.ends_with(&format!(".{kind}"))) {
                    let one = std::slice::from_ref;
                    let of = |dir| open(one(dir), &path, &of_the_server);
                    for found in dirs.iter().map(of) {
                        let private = found.is_err_and(|why| why.contains("passwords"));
                        assert!(!private, "{path}");
                    }
                    seen += 1;
                }
            }
        }
        println!("{seen} texts");
        assert!(seen > 100);
    }

    #[test]
    fn links_are_not_followed() {
        let (folder, dirs) = game("links");
        let (from, to) = (folder.0.join("elsewhere"), dirs[0].join("maps/link"));
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("a.txt"), "secret").unwrap();
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            // It takes what follows a / for a switch.
            .args([&to, &from].map(|path| path.to_string_lossy().replace('/', "\\")))
            .output()
            .is_ok_and(|o| o.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&from, &to).is_ok();
        assert!(made, "a folder link can be made without rights");
        assert!(read(&dirs, "maps/link/a.txt").is_err());
        assert!(info(&dirs, "maps/link/a.txt").is_err());
        assert!(list(&dirs, "maps/link").is_err());
        let names = list(&dirs, "maps").unwrap().unwrap();
        assert!(!names.iter().any(|n| n.starts_with("link")), "{names:?}");
        assert!(!is_what_it_seems(&dirs[0], &to.join("a.txt"), false));
        // Another name for a file of configuration: the name on the disk counts.
        let hidden = dirs[0].join("server.cfg");
        assert!(!is_what_it_seems(&dirs[0], &hidden, false));
        assert!(is_what_it_seems(
            &dirs[0],
            &dirs[0].join("mapcycle.txt"),
            false
        ));
        // Taken away as a link, so that nothing behind it goes with the folder.
        let _ = fs::remove_dir(&to).or_else(|_| fs::remove_file(&to));
    }
}
