//! The folder of files that each plugin has for itself, `data/plugins/<id>/`.
//!
//! A plugin names files by a path below its folder. No name leads out of it: names are checked in
//! the same way on every system, and nothing is followed that is a link. A plugin cannot make
//! links, so only who has the disk anyway could put one there.

use std::collections::HashMap;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// The most bytes of one file that are read at once.
pub(crate) const MAX_READ: u64 = 4 << 20;
const MAX_PATH_BYTES: usize = 200;
const MAX_DEPTH: usize = 8;

/// What a plugin may have.
#[derive(Debug)]
struct Limits {
    /// Bytes of one file.
    file: u64,
    /// Bytes of all its files.
    all: u64,
    /// Files and folders.
    entries: usize,
    /// The folder is not counted again before this time is over: it takes long when it is full.
    recount: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: MAX_READ,
            all: 64 << 20,
            entries: 1024,
            recount: Duration::from_secs(1),
        }
    }
}

/// A new file is written under this name, which no plugin can use, and then takes its place.
const NEW: &str = ".new";

/// What a plugin has in its folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Used {
    bytes: u64,
    /// Files and folders.
    entries: usize,
}

/// What a plugin had when its folder was counted, with its changes since then.
#[derive(Debug, Clone, Copy)]
struct Known {
    used: Used,
    counted: Instant,
    /// False after a change that went wrong: then these are the larger numbers.
    sure: bool,
}

/// A file that comes in pieces, until the last one is there.
#[derive(Debug)]
struct Pending {
    path: String,
    bytes: Vec<u8>,
}

/// Where a piece of a file belongs.
#[derive(Debug, Clone, Copy)]
pub struct Piece {
    /// The bytes that came before it.
    pub from: u64,
    /// Whether it is the last one.
    pub last: bool,
}

/// The folders of all plugins.
#[derive(Debug, Default)]
pub struct PluginFiles {
    root: Option<PathBuf>,
    /// Counted at the first change of each plugin, and again when it seems too much: who runs the
    /// server may have taken files away.
    used: HashMap<String, Known>,
    /// At most one file of each plugin.
    pending: HashMap<String, Pending>,
    limits: Limits,
}

pub(crate) type Result<T> = std::result::Result<T, String>;

/// Whether Windows takes the name for a device, whatever comes after the first dot.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let number = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    let mut number = number.unwrap_or("").chars();
    let digit = |c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³');
    number.next().is_some_and(digit) && number.next().is_none()
}

/// Why a name of a file or folder cannot be used.
pub(crate) fn wrong_name(name: &str) -> Option<&'static str> {
    let refused = |c: char| c.is_control() || "<>:\"|?*\\".contains(c);
    if name.is_empty() {
        Some("a part of it is empty")
    } else if name.starts_with('.') {
        Some("no name starts with a dot, and `..` does not lead out of the folder")
    } else if name.contains(refused) {
        Some("names have none of < > : \" | ? * \\, and folders are parted by /")
    } else if name.ends_with(['.', ' ']) || name.starts_with(' ') {
        Some("no name ends with a dot or has a space at its ends")
    } else if is_device(name) {
        Some("Windows keeps this name for a device")
    } else {
        None
    }
}

/// The parts of a path below the folder of a plugin.
fn parts(path: &str) -> Result<Vec<&str>> {
    let parts: Vec<&str> = path.split('/').collect();
    let why = if path.len() > MAX_PATH_BYTES {
        Some("it is too long")
    } else if parts.len() > MAX_DEPTH {
        Some("it has too many folders")
    } else {
        parts.iter().find_map(|part| wrong_name(part))
    };
    match why {
        Some(why) => Err(format!("`{path}` is no path of a file: {why}")),
        None => Ok(parts),
    }
}

/// What is at a place, never what a link there leads to.
pub(crate) fn look(at: &Path, path: &str) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(at) {
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(Some(meta)),
        Ok(_) => Err(format!("`{path}` goes over a link, which is not followed")),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(failed(path, "read", &e)),
    }
}

pub(crate) fn failed(path: &str, what: &str, error: &io::Error) -> String {
    format!("`{path}` cannot be {what}: {error}")
}

/// The place of `path` below `home`, and what is there.
pub(crate) fn find_below(home: PathBuf, path: &str) -> Result<(PathBuf, Option<Metadata>)> {
    let mut at = home;
    let mut found = None;
    for part in parts(path)? {
        at.push(part);
        found = look(&at, path)?;
    }
    Ok((at, found))
}

/// The bytes of the file `at` from the byte `from` on, at most `most` and never more than `limit`.
/// Without `most` a larger file is refused.
pub(crate) fn read_bytes(
    at: &Path,
    path: &str,
    meta: &Metadata,
    from: u64,
    most: Option<u64>,
    limit: u64,
) -> Result<Vec<u8>> {
    if most.is_none() && meta.len() > limit {
        return Err(format!("`{path}` is larger than {} MB", limit >> 20));
    }
    let mut bytes = Vec::new();
    File::open(at)
        .and_then(|mut file| {
            file.seek(SeekFrom::Start(from))?;
            file.take(most.unwrap_or(limit).min(limit))
                .read_to_end(&mut bytes)
        })
        .map_err(|e| failed(path, "read", &e))?;
    Ok(bytes)
}

/// The text in `bytes`, which start at the byte `from` of a file with `len` bytes. A letter that is
/// cut off at the end is left out.
pub(crate) fn text_of(bytes: Vec<u8>, path: &str, from: u64, len: u64) -> Result<String> {
    String::from_utf8(bytes).or_else(|e| {
        let good = e.utf8_error();
        let cut = good.error_len().is_none() && from + e.as_bytes().len() as u64 != len;
        let mut bytes = e.into_bytes();
        bytes.truncate(good.valid_up_to());
        match cut {
            true => Ok(String::from_utf8(bytes).unwrap_or_default()),
            false => Err(format!(
                "`{path}` is no text in UTF-8 (byte {})",
                from + good.valid_up_to() as u64
            )),
        }
    })
}

/// The names in the folder `at`, those of folders with a `/` behind, without order. Links and
/// names that no plugin can use are left out.
pub(crate) fn names_in(at: &Path, path: &str) -> Result<impl Iterator<Item = String>> {
    let entries = fs::read_dir(at).map_err(|e| failed(path, "read", &e))?;
    Ok(entries.flatten().filter_map(|entry| {
        let (name, kind) = (
            entry.file_name().into_string().ok()?,
            entry.file_type().ok()?,
        );
        let usable = wrong_name(&name).is_none() && (kind.is_file() || kind.is_dir());
        usable.then(|| name + if kind.is_dir() { "/" } else { "" })
    }))
}

/// How large a file is and when it was written, in seconds since 1970.
pub(crate) fn size_and_time(meta: &Metadata) -> (u64, i64) {
    let written = meta.modified().ok();
    let written = written.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    (meta.len(), written.map_or(0, |at| at.as_secs() as i64))
}

/// Everything below `dir`, links left out.
fn count(dir: &Path) -> Used {
    let mut used = Used::default();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            used.entries += 1;
            if meta.is_dir() {
                folders.push(entry.path());
            } else if meta.is_file() {
                used.bytes += meta.len();
            }
        }
    }
    used
}

impl PluginFiles {
    /// From now on the folders are in `root`; before, plugins have no files.
    pub fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.used.clear();
        self.pending.clear();
    }

    /// The folder of a plugin.
    fn home(&self, id: &str) -> Result<PathBuf> {
        let root = self.root.as_ref();
        let root = root.ok_or("plugins have no files here: this game keeps nothing on the disk")?;
        if id.contains('/') || wrong_name(id).is_some() {
            return Err(format!("the id `{id}` cannot be the name of a folder"));
        }
        let home = root.join(id);
        look(&home, id)?;
        Ok(home)
    }

    /// The place of `path`, and what is there.
    fn find(&self, id: &str, path: &str) -> Result<(PathBuf, Option<Metadata>)> {
        find_below(self.home(id)?, path)
    }

    fn find_file(&self, id: &str, path: &str) -> Result<(PathBuf, Option<Metadata>)> {
        let (at, found) = self.find(id, path)?;
        if found.as_ref().is_some_and(Metadata::is_dir) {
            return Err(format!("`{path}` is a folder"));
        }
        Ok((at, found))
    }

    /// What the plugin has after a change, if it may make it: `gone` bytes less and `new` bytes and
    /// `entries` more.
    fn after(&mut self, id: &str, path: &str, gone: u64, new: u64, entries: usize) -> Result<Used> {
        let sum = |used: Used| Used {
            bytes: used.bytes.saturating_sub(gone) + new,
            entries: used.entries + entries,
        };
        let too_much = |after: Used| {
            if new > 0 && after.bytes > self.limits.all {
                let most = self.limits.all >> 20;
                Some(format!("`{path}`: a plugin has at most {most} MB of files"))
            } else if entries > 0 && after.entries > self.limits.entries {
                let most = self.limits.entries;
                Some(format!(
                    "`{path}`: a plugin has at most {most} files and folders"
                ))
            } else {
                None
            }
        };
        let known = self.used.get(id).copied().filter(|known| {
            let fits = known.sure && too_much(sum(known.used)).is_none();
            fits || known.counted.elapsed() < self.limits.recount
        });
        let known = match known {
            Some(known) => known,
            None => {
                let home = self.home(id)?;
                // A server that went down in the middle of a write leaves this, and the plugin
                // cannot delete it.
                let _ = fs::remove_file(home.join(NEW));
                let known = Known {
                    used: count(&home),
                    counted: Instant::now(),
                    sure: true,
                };
                self.used.insert(id.to_string(), known);
                known
            }
        };
        let after = sum(known.used);
        match too_much(after) {
            Some(why) => Err(why),
            None => Ok(after),
        }
    }

    /// Keeps the numbers after a change. When it went wrong nobody knows them: the larger ones
    /// count until the folder is counted again.
    fn keep<T>(&mut self, id: &str, after: Used, done: io::Result<T>) -> io::Result<T> {
        if let Some(known) = self.used.get_mut(id) {
            if done.is_ok() {
                known.used = after;
            } else {
                known.used.bytes = known.used.bytes.max(after.bytes);
                known.used.entries = known.used.entries.max(after.entries);
                known.sure = false;
            }
        }
        done
    }

    /// The folders of `path` that are not there yet.
    fn missing(&self, id: &str, path: &str) -> Result<usize> {
        let mut at = self.home(id)?;
        let mut missing = 0;
        let parts = parts(path)?;
        for part in &parts[..parts.len() - 1] {
            at.push(part);
            missing += usize::from(look(&at, path)?.is_none());
        }
        Ok(missing)
    }

    /// The text of a file from the byte `from` on, `None` if there is no such file. At most `most`
    /// bytes, ending with a whole letter.
    pub fn read(
        &self,
        id: &str,
        path: &str,
        from: u64,
        most: Option<u64>,
    ) -> Result<Option<String>> {
        let (at, Some(meta)) = self.find_file(id, path)? else {
            return Ok(None);
        };
        let bytes = read_bytes(&at, path, &meta, from, most, self.limits.file)?;
        text_of(bytes, path, from, meta.len()).map(Some)
    }

    /// The bytes of a file from the byte `from` on, at most `most`; `None` if there is no such file.
    pub fn read_raw(
        &self,
        id: &str,
        path: &str,
        from: u64,
        most: Option<u64>,
    ) -> Result<Option<Vec<u8>>> {
        let (at, Some(meta)) = self.find_file(id, path)? else {
            return Ok(None);
        };
        read_bytes(&at, path, &meta, from, most, self.limits.file).map(Some)
    }

    /// Puts `bytes` in the place of the file, or behind what is in it. Makes the folders of the
    /// path.
    pub fn write(
        &mut self,
        id: &str,
        path: &str,
        bytes: impl AsRef<[u8]>,
        append: bool,
    ) -> Result<()> {
        let bytes = bytes.as_ref();
        let (at, found) = self.find_file(id, path)?;
        let old = found.as_ref().map_or(0, Metadata::len);
        let kept = if append { old } else { 0 };
        let new = kept + bytes.len() as u64;
        if new > self.limits.file {
            let most = self.limits.file >> 20;
            return Err(format!("`{path}`: a file has at most {most} MB"));
        }
        let entries = self.missing(id, path)? + usize::from(found.is_none());
        let after = self.after(id, path, old, new, entries)?;
        let home = self.home(id)?;
        let write = || {
            fs::create_dir_all(at.parent().unwrap_or(&home))?;
            if append {
                let mut file = OpenOptions::new().create(true).append(true).open(&at)?;
                // Nothing of it, or all.
                return file.write_all(bytes).inspect_err(|_| {
                    let _ = file.set_len(old);
                });
            }
            // The old file stays whole until the new one is.
            let new = home.join(NEW);
            let _ = fs::remove_file(&new);
            let mut file = OpenOptions::new().create_new(true).write(true).open(&new)?;
            let written = file.write_all(bytes);
            drop(file);
            written
                .and_then(|()| fs::rename(&new, &at))
                .inspect_err(|_| {
                    let _ = fs::remove_file(&new);
                })
        };
        let done = write();
        self.keep(id, after, done)
            .map_err(|e| failed(path, "written", &e))
    }

    /// As [`write`](Self::write), for bytes that come in pieces. The file changes with the last
    /// one, so it is never cut off in the middle.
    pub fn write_piece(
        &mut self,
        id: &str,
        path: &str,
        bytes: &[u8],
        append: bool,
        piece: Piece,
    ) -> Result<()> {
        let mut all = match self.pending.remove(id) {
            _ if piece.from == 0 => Vec::new(),
            Some(p) if p.path == path && p.bytes.len() as u64 == piece.from => p.bytes,
            _ => {
                return Err(format!(
                    "`{path}`: this piece does not follow the one before"
                ));
            }
        };
        if (all.len() + bytes.len()) as u64 > self.limits.file {
            let most = self.limits.file >> 20;
            return Err(format!("`{path}`: a file has at most {most} MB"));
        }
        all.extend_from_slice(bytes);
        if piece.last {
            return self.write(id, path, all, append);
        }
        self.find_file(id, path)?;
        let path = path.to_string();
        self.pending
            .insert(id.to_string(), Pending { path, bytes: all });
        Ok(())
    }

    /// Deletes a file or an empty folder. False if it was not there.
    pub fn delete(&mut self, id: &str, path: &str) -> Result<bool> {
        let (at, Some(meta)) = self.find(id, path)? else {
            return Ok(false);
        };
        let bytes = if meta.is_dir() { 0 } else { meta.len() };
        let mut after = self.after(id, path, bytes, 0, 0)?;
        after.entries = after.entries.saturating_sub(1);
        let done = match meta.is_dir() {
            true => fs::remove_dir(&at),
            false => fs::remove_file(&at),
        };
        self.keep(id, after, done)
            .map(|()| true)
            .map_err(|e| failed(path, "deleted", &e))
    }

    /// Gives a file another name, in the place of a file that has it. False if it was not there.
    pub fn rename(&mut self, id: &str, path: &str, to: &str) -> Result<bool> {
        let (at, Some(_)) = self.find_file(id, path)? else {
            return Ok(false);
        };
        let (new, old) = self.find_file(id, to)?;
        // Windows finds `A.TXT` under the name `a.txt`: no file goes then, only the name changes.
        let place = |at: &Path| fs::canonicalize(at).ok();
        if old.is_some() && place(&at).is_some_and(|at| place(&new) == Some(at)) {
            return fs::rename(&at, &new)
                .map(|()| true)
                .map_err(|e| failed(path, "renamed", &e));
        }
        let entries = self.missing(id, to)?;
        let gone = old.as_ref().map_or(0, Metadata::len);
        let mut after = self.after(id, to, gone, 0, entries)?;
        after.entries = after.entries.saturating_sub(old.iter().len());
        let folder = new.parent().map_or(Ok(()), fs::create_dir_all);
        let done = folder.and_then(|()| fs::rename(&at, &new));
        self.keep(id, after, done)
            .map(|()| true)
            .map_err(|e| failed(path, "renamed", &e))
    }

    /// The names in a folder in their order, those of folders with a `/` behind; `None` without
    /// such a folder. An empty path is the folder of the plugin itself.
    pub fn list(&self, id: &str, path: &str) -> Result<Option<Vec<String>>> {
        let at = match path {
            "" => self.home(id)?,
            path => self.find(id, path)?.0,
        };
        match look(&at, path)? {
            None if path.is_empty() => return Ok(Some(Vec::new())),
            Some(meta) if meta.is_dir() => {}
            _ => return Ok(None),
        }
        // Somebody else may have put more there than a plugin may.
        let names = names_in(&at, path)?.take(self.limits.entries);
        let mut names: Vec<String> = names.collect();
        names.sort();
        Ok(Some(names))
    }

    /// How large a file is and when it was written, in seconds since 1970.
    pub fn info(&self, id: &str, path: &str) -> Result<Option<(u64, i64)>> {
        let (_, found) = self.find(id, path)?;
        let file = found.filter(Metadata::is_file);
        Ok(file.as_ref().map(size_and_time))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> (Self, PluginFiles) {
            let name = format!("plugin-files-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&folder.0);
            let mut files = PluginFiles::default();
            files.set_root(folder.0.join("plugins"));
            (folder, files)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_id_that_is_no_folder_name_has_no_files() {
        let (folder, mut files) = Folder::new("ids");
        for id in [
            "", ".", "..", "../other", "a/b", "a\\b", "C:", "con", "nul.txt", "end.",
        ] {
            assert!(files.write(id, "a.txt", "x", false).is_err(), "{id}");
        }
        assert!(!folder.0.exists());
    }

    #[test]
    fn no_name_leads_out_of_the_folder() {
        let (folder, mut files) = Folder::new("out");
        fs::create_dir_all(folder.0.join("plugins/other")).unwrap();
        fs::write(folder.0.join("secret.txt"), "secret").unwrap();
        fs::write(folder.0.join("plugins/other/a.txt"), "theirs").unwrap();
        let outside = folder.0.join("secret.txt");
        let absolute = outside.to_str().unwrap();
        let slashes = absolute.replace('\\', "/");
        let long = "a".repeat(MAX_PATH_BYTES + 1);
        for path in [
            "../other/a.txt",
            "../../secret.txt",
            "logs/../../other/a.txt",
            "..\\other\\a.txt",
            "logs\\..\\..\\other\\a.txt",
            "..",
            "...",
            ". ./other/a.txt",
            ".. /other/a.txt",
            ".",
            "",
            "/etc/passwd",
            "//server/share/a.txt",
            "\\\\server\\share",
            "\\\\?\\C:\\a.txt",
            "\\\\.\\C:",
            "C:a.txt",
            "C:/a.txt",
            "a.txt:stream",
            "a.txt::$DATA",
            "a//b.txt",
            "a/",
            "a.txt.",
            "a.txt ",
            " a.txt",
            "logs./a.txt",
            ".hidden",
            ".new",
            "a\0.txt",
            "a\n.txt",
            "a*.txt",
            "NUL",
            "nul.txt",
            "logs/con",
            "Aux .txt",
            "com1.log",
            "LPT9",
            "COM¹",
            "conin$",
            "1/2/3/4/5/6/7/8/9",
            absolute,
            &slashes,
            &long,
        ] {
            assert!(files.read("me", path, 0, None).is_err(), "{path:?}");
            assert!(files.write("me", path, "x", false).is_err(), "{path:?}");
            assert!(files.write("me", path, "x", true).is_err(), "{path:?}");
            assert!(files.delete("me", path).is_err(), "{path:?}");
            assert!(files.info("me", path).is_err(), "{path:?}");
            assert!(
                path.is_empty() || files.list("me", path).is_err(),
                "{path:?}"
            );
            files.write("me", "mine.txt", "mine", false).unwrap();
            assert!(files.rename("me", "mine.txt", path).is_err(), "{path:?}");
            assert!(files.rename("me", path, "taken.txt").is_err(), "{path:?}");
        }
        assert_eq!(files.list("me", "").unwrap().unwrap(), ["mine.txt"]);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
        for id in ["..", "a/b", "a\\b", "nul", "", ".", "C:"] {
            assert!(files.write(id, "a.txt", "x", false).is_err(), "{id:?}");
            assert!(files.list(id, "").is_err(), "{id:?}");
        }
        for path in [
            "console.txt",
            "common/com10.txt",
            "nullify",
            "a..b.txt",
            "Größe 1.txt",
        ] {
            files.write("me", path, "fine", false).expect(path);
        }
    }

    /// A link to a folder, made as an administrator could: on Windows a junction, which needs no
    /// rights.
    fn link(to: &Path, at: &Path) -> bool {
        #[cfg(windows)]
        {
            // It takes what follows a / for a switch.
            let path = |path: &Path| path.to_string_lossy().replace('/', "\\");
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J", &path(at), &path(to)])
                .output();
            made.is_ok_and(|made| made.status.success())
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(to, at).is_ok()
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = (to, at);
            false
        }
    }

    #[test]
    fn links_are_not_followed() {
        let (folder, mut files) = Folder::new("links");
        let outside = folder.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        files.write("me", "a.txt", "mine", false).unwrap();
        let home = folder.0.join("plugins/me");
        let made = link(&outside, &home.join("way"));
        assert!(made || cfg!(not(any(windows, unix))), "no link was made");
        if !made {
            return;
        }
        for path in ["way", "way/secret.txt", "way/new.txt"] {
            assert!(files.read("me", path, 0, None).is_err(), "{path}");
            assert!(files.write("me", path, "x", false).is_err(), "{path}");
            assert!(files.write("me", path, "x", true).is_err(), "{path}");
            assert!(files.delete("me", path).is_err(), "{path}");
            assert!(files.info("me", path).is_err(), "{path}");
            assert!(files.list("me", path).is_err(), "{path}");
            assert!(files.rename("me", "a.txt", path).is_err(), "{path}");
            assert!(files.rename("me", path, "b.txt").is_err(), "{path}");
        }
        assert_eq!(files.list("me", "").unwrap().unwrap(), ["a.txt"]);
        assert!(link(&outside, &folder.0.join("plugins/theirs")));
        assert!(files.read("theirs", "secret.txt", 0, None).is_err());
        assert!(files.list("theirs", "").is_err());
        assert!(files.write("theirs", "new.txt", "x", false).is_err());
        assert!(files.delete("theirs", "secret.txt").is_err());
        assert!(files.rename("theirs", "secret.txt", "a.txt").is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        // The links go, what they lead to stays.
        let _ = fs::remove_dir(home.join("way"));
        let _ = fs::remove_dir(folder.0.join("plugins/theirs"));
        let _ = fs::remove_file(home.join("way"));
        let _ = fs::remove_file(folder.0.join("plugins/theirs"));
    }

    #[test]
    fn files_are_written_read_and_moved() {
        let (_folder, mut files) = Folder::new("use");
        assert_eq!(files.list("me", "").unwrap().unwrap(), [""; 0]);
        assert_eq!(files.read("me", "a.txt", 0, None).unwrap(), None);
        files.write("me", "logs/day.txt", "one\n", true).unwrap();
        files.write("me", "logs/day.txt", "zwölf\n", true).unwrap();
        let all = files.read("me", "logs/day.txt", 0, None).unwrap();
        assert_eq!(all.as_deref(), Some("one\nzwölf\n"));
        // Never half a letter.
        let piece = files.read("me", "logs/day.txt", 4, Some(3)).unwrap();
        assert_eq!(piece.as_deref(), Some("zw"));
        assert_eq!(
            files
                .read("me", "logs/day.txt", 99, Some(9))
                .unwrap()
                .unwrap(),
            ""
        );
        let (size, at) = files.info("me", "logs/day.txt").unwrap().unwrap();
        assert!(size == 11 && at > 1_700_000_000, "{size} {at}");
        assert_eq!(files.info("me", "logs").unwrap(), None);
        assert!(files.read("me", "logs", 0, None).is_err());
        assert!(files.delete("me", "logs").is_err(), "not empty");
        assert!(files.rename("me", "logs/day.txt", "old/day.txt").unwrap());
        assert!(!files.rename("me", "logs/day.txt", "b.txt").unwrap());
        assert!(files.delete("me", "logs").unwrap());
        assert!(!files.delete("me", "logs").unwrap());
        assert_eq!(files.list("me", "").unwrap().unwrap(), ["old/"]);
        assert_eq!(files.list("me", "old").unwrap().unwrap(), ["day.txt"]);
        assert_eq!(files.list("me", "logs").unwrap(), None);
        files.write("me", "old/day.txt", "new", false).unwrap();
        assert_eq!(
            files.read("me", "old/day.txt", 0, None).unwrap().unwrap(),
            "new"
        );
        assert_eq!(files.read("you", "old/day.txt", 0, None).unwrap(), None);
        let home = files.home("me").unwrap();
        fs::write(home.join("raw.bin"), b"ab\xff").unwrap();
        let why = files.read("me", "raw.bin", 0, None).unwrap_err();
        assert!(why.contains("byte 2"), "{why}");
        assert!(PluginFiles::default().write("me", "a", "x", false).is_err());
    }

    #[test]
    fn a_plugin_cannot_fill_the_disk() {
        let (folder, mut files) = Folder::new("full");
        files.limits = Limits {
            file: 100,
            all: 250,
            entries: 5,
            recount: Duration::ZERO,
        };
        let large = "x".repeat(100);
        files.write("me", "a.txt", &large, false).unwrap();
        assert!(files.write("me", "a.txt", "x", true).is_err());
        assert!(
            files
                .write("me", "b.txt", format!("{large}x"), false)
                .is_err()
        );
        files.write("me", "b.txt", &large, false).unwrap();
        assert!(files.write("me", "c.txt", &large, false).is_err());
        files.write("me", "a.txt", "small", false).unwrap();
        files.write("me", "c.txt", &large, false).unwrap();
        files.write("you", "c.txt", &large, false).unwrap();
        // Renaming onto a file and deleting give the room back.
        assert!(files.write("me", "d.txt", &large, false).is_err());
        files.rename("me", "a.txt", "b.txt").unwrap();
        files.write("me", "d.txt", &large, false).unwrap();
        files.delete("me", "d.txt").unwrap();
        files.write("me", "d.txt", &large, false).unwrap();
        // So does who runs the server.
        assert!(files.write("me", "e.txt", &large, false).is_err());
        fs::remove_file(folder.0.join("plugins/me/d.txt")).unwrap();
        files.write("me", "e.txt", &large, false).unwrap();

        for n in 0..5 {
            files.write("many", &format!("{n}"), "", false).unwrap();
        }
        assert!(files.write("many", "one more", "", false).is_err());
        assert!(files.rename("many", "0", "new/0").is_err());
        files.write("many", "0", "changed", false).unwrap();
        files.delete("many", "0").unwrap();
        // The folder is one, too.
        assert!(files.write("many", "folder/0", "", false).is_err());
        files.delete("many", "1").unwrap();
        files.write("many", "folder/0", "", false).unwrap();
    }

    #[test]
    fn a_file_renamed_onto_itself_still_counts() {
        let (_folder, mut files) = Folder::new("itself");
        files.limits = Limits {
            file: 100,
            all: 250,
            entries: 3,
            ..Limits::default()
        };
        let large = "x".repeat(80);
        for name in ["a.txt", "b.txt", "c.txt"] {
            files.write("me", name, &large, false).unwrap();
            assert!(files.rename("me", name, name).unwrap());
            if cfg!(windows) {
                let other = name.to_ascii_uppercase();
                assert!(files.rename("me", name, &other).unwrap());
                assert!(files.list("me", "").unwrap().unwrap().contains(&other));
                assert!(files.rename("me", &other, name).unwrap());
            }
        }
        assert!(files.write("me", "d.txt", "", false).is_err());
        assert!(files.write("me", "a.txt", &large, true).is_err());
        assert_eq!(files.list("me", "").unwrap().unwrap().len(), 3);
    }

    #[test]
    fn a_full_folder_is_not_counted_for_each_refused_write() {
        let (folder, mut files) = Folder::new("often");
        files.limits.entries = 2;
        files.write("me", "a", "", false).unwrap();
        files.write("me", "b", "", false).unwrap();
        let counted = files.used["me"].counted;
        fs::remove_file(folder.0.join("plugins/me/b")).unwrap();
        // The folder has room, which only counting tells.
        assert!(files.write("me", "c", "", false).is_err());
        assert!(files.write("me", "c", "", false).is_err());
        assert_eq!(files.used["me"].counted, counted);
        files.limits.recount = Duration::ZERO;
        files.write("me", "c", "", false).unwrap();
        // Neither for each change that goes wrong: `a` is no folder that is empty.
        files.limits = Limits::default();
        files.write("me", "dir/a", "x", false).unwrap();
        let counted = files.used["me"].counted;
        for _ in 0..3 {
            assert!(files.delete("me", "dir").is_err());
        }
        assert_eq!(files.used["me"].counted, counted);
        files.delete("me", "dir/a").unwrap();
    }

    #[test]
    fn what_a_broken_write_left_goes() {
        let (folder, mut files) = Folder::new("left");
        let home = folder.0.join("plugins/me");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(NEW), "x".repeat(100)).unwrap();
        files.write("me", "a.txt", "mine", true).unwrap();
        assert!(!home.join(NEW).exists());
        assert_eq!(
            files.used["me"].used,
            Used {
                bytes: 4,
                entries: 1
            }
        );
        // Nor does a write leave one that goes wrong.
        fs::create_dir_all(home.join(NEW)).unwrap();
        assert!(files.write("me", "a.txt", "other", false).is_err());
        assert_eq!(files.read("me", "a.txt", 0, None).unwrap().unwrap(), "mine");
    }

    #[test]
    fn a_file_in_pieces_is_there_with_the_last_one() {
        let (_folder, mut files) = Folder::new("pieces");
        files.limits.file = 10;
        let mut put = |text: &str, append, from, last| {
            let done = files.write_piece("me", "a", text.as_bytes(), append, Piece { from, last });
            let now = files.read("me", "a", 0, None).unwrap();
            (done.is_ok(), now.unwrap_or_default())
        };
        assert_eq!(put("old", false, 0, true), (true, "old".into()));
        assert_eq!(put("new", false, 0, false), (true, "old".into()));
        assert_eq!(put("er", false, 3, true), (true, "newer".into()));
        assert_eq!(put("+", true, 0, false), (true, "newer".into()));
        assert_eq!(put("+", true, 1, true), (true, "newer++".into()));
        // Too much: the file stays as it is, and the rest has nothing to follow.
        assert_eq!(put("123456", false, 0, false).1, "newer++");
        assert_eq!(put("78901", false, 6, false), (false, "newer++".into()));
        assert_eq!(put("x", false, 11, true), (false, "newer++".into()));
        // A piece that is missing, too.
        assert_eq!(put("123", false, 0, false).1, "newer++");
        assert_eq!(put("5", false, 4, true), (false, "newer++".into()));
        assert!(
            files
                .write_piece(
                    "me",
                    "../b",
                    b"x",
                    false,
                    Piece {
                        from: 0,
                        last: false
                    }
                )
                .is_err()
        );
    }
}
