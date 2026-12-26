//! What plugins may read of the folders of the game: maps, lists, sprites and the like. Nothing
//! that can hold a password or the address of a player, and nothing outside of the folders.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

use crate::plugin_files::{
    MAX_READ, Result, find_below, look, names_in, read_bytes, size_and_time, text_of,
};

/// The kinds of files that may be read. Configuration (`.cfg`, `.rc`), databases and logs are not
/// among them.
const KINDS: [&str; 19] = [
    "bmp", "bsp", "gam", "inf", "ini", "lst", "mdl", "mp3", "nav", "pts", "res", "sc", "spr",
    "tga", "txt", "wad", "wav", "way", "wpt",
];
/// Folders with what the server and other plugins keep: chat, addresses, ids of players.
const PRIVATE_FOLDERS: [&str; 5] = ["data", "logs", "demos", "mods", "plugins"];
/// Where AMX Mod X keeps the passwords of admins and players, what looks like such a file, and
/// copies of it or of a configuration under another name (`users.ini.txt`, `server.cfg.txt`).
const PRIVATE_WORDS: [&str; 16] = [
    "users", "vault", "admin", "pass", "pwd", "rcon", "sql", "secret", "token", "apikey",
    "account", "bans", "banned", "condump", ".cfg", ".rc",
];
/// The configurations of a server, whatever their kind is.
const PRIVATE_STEMS: [&str; 5] = ["server", "listenserver", "autoexec", "config", "userconfig"];

/// The most names of one folder that are given.
const MAX_NAMES: usize = 4000;

/// Why a plugin does not get at a file or folder.
fn refused(path: &str, is_folder: bool) -> Option<&'static str> {
    // Other letters could stand for these on some disks, and `~` is in the short names of Windows.
    if !path.is_ascii() || path.contains('~') {
        return Some("names have only ASCII letters here, and no ~");
    }
    let path = path.to_ascii_lowercase();
    let parts: Vec<&str> = path.split('/').collect();
    let (name, folders) = parts.split_last()?;
    let folders = if is_folder { &parts[..] } else { folders };
    let private = |f: &&str| PRIVATE_FOLDERS.contains(f) || f.starts_with("admin");
    if folders.iter().any(private) {
        return Some("this folder is private");
    }
    if is_folder {
        return None;
    }
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    if !KINDS.contains(&kind) {
        return Some("plugins do not read files of this kind");
    }
    // `server_old.txt` and `config (2).txt`, but not `servers.lst`.
    let stem = name.split(|c: char| !c.is_ascii_alphabetic()).next();
    let secret = stem.is_some_and(|stem| PRIVATE_STEMS.contains(&stem))
        || PRIVATE_WORDS.iter().any(|w| name.contains(w));
    secret.then_some("it may hold passwords")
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
) -> Result<Option<String>> {
    let Some((at, meta)) = find(dirs, path, false)? else {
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
) -> Result<Option<Vec<u8>>> {
    let Some((at, meta)) = find(dirs, path, false)? else {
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
        names.retain(|name| match name.strip_suffix('/') {
            Some(folder) => refused(folder, true).is_none(),
            None => refused(name, false).is_none(),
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
        let read = |path: &str| read(&dirs, path, 0, None).unwrap();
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
        let maps = ["c1a0.bsp", "de_dust2.bsp", "de_dust2.txt"];
        assert_eq!(list("maps").unwrap(), maps);
        assert_eq!(
            list("").unwrap(),
            ["addons/", "configs/", "mapcycle.txt", "maps/"]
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
            assert!(read(&dirs, path, 0, None).is_err(), "{path:?}");
            assert!(info(&dirs, path).is_err(), "{path:?}");
        }
        for path in [
            "servers.lst",
            "configs.ini",
            "motd.txt",
            "maps/de_dust2.nav",
        ] {
            assert_eq!(read(&dirs, path, 0, None), Ok(None), "{path:?}");
        }
        for path in ["logs", "..", "maps/..", "addons/amxmodx/data", "/", "C:"] {
            assert!(list(&dirs, path).is_err(), "{path:?}");
        }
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
        assert!(read(&dirs, "maps/link/a.txt", 0, None).is_err());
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
