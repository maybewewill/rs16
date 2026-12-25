//! What plugins store, as files in a folder: one JSON file per plugin, one for what it keeps about
//! players, one for the vaults and one for the leaderboards.
//!
//! Everything is read once at the start and answered from memory. Changes are written by a
//! thread of their own, at most every [`WRITE_EVERY`], so neither a slow disk nor a plugin that
//! stores at every shot holds up the game. A file is written beside the old one and then takes
//! its place; one that cannot be read is put aside, never overwritten. One server at a time
//! saves in a folder: it holds a lock on a file there, which the system gives back when the
//! server ends, however it ends.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use cs_platform::ConfigStorage;
use tracing::warn;

use crate::crash_dump::{JsonParser, JsonValue};
use crate::storage::{LEADERBOARD_STORAGE_KEY, LeaderboardStore, NVAULT_STORAGE_KEY, NVaultStore};

/// The least time between two writes.
pub const WRITE_EVERY: Duration = Duration::from_secs(2);
/// What one plugin may keep.
pub const MAX_PLUGIN_BYTES: usize = 16 * 1024 * 1024;

const VAULTS: &str = "vaults";
const LEADERBOARDS: &str = "leaderboards";
/// No name of Windows' devices (`con`, `nul`) starts with this.
const PLUGIN_PREFIX: &str = "plugin-";
/// The keys that start with the first are entries of a file that starts with the second.
const ENTRY_FILES: [(&str, &str); 3] = [
    ("mod:", PLUGIN_PREFIX),
    ("players:", "players-"),
    ("shared:", "shared-"),
];

const LOCK: &str = "in-use.lock";

/// Whether this server may write into its folder.
enum Lock {
    /// Not asked for yet, because the folder is not there.
    None,
    Held(#[allow(dead_code)] File),
    /// Another server has it.
    Other,
}

enum Job {
    Write(PathBuf, String),
    /// Entries of a file that are new, or gone. The writer has its own copy of such a file, for
    /// to make the text of a large one takes too long for a frame of the game.
    Entries(PathBuf, BTreeMap<String, Option<String>>),
    /// The entries that a file has already.
    Known(PathBuf, BTreeMap<String, String>),
    /// Answered when everything before it is on the disk.
    Done(Sender<()>),
}

#[derive(Default)]
struct PluginFile {
    entries: BTreeMap<String, String>,
    bytes: usize,
}

/// [`ConfigStorage`] of a server: files in one folder.
pub struct DataDirStorage {
    root: PathBuf,
    plugins: BTreeMap<String, PluginFile>,
    /// The vaults, the leaderboards, and what is kept in memory only (fault dumps have files
    /// of their own).
    whole: BTreeMap<String, String>,
    /// File names without `.json`, and which entries of them.
    changed: BTreeMap<String, BTreeSet<String>>,
    /// Files there is no reading and no putting aside of. They are left as they are.
    locked: BTreeSet<String>,
    lock: Lock,
    last_write: Option<Instant>,
    writer: Option<(Sender<Job>, std::thread::JoinHandle<()>)>,
}

/// The file and the entry of a key, `None` for one that is not written.
fn place(key: &str) -> Option<(String, Option<&str>)> {
    if key == NVAULT_STORAGE_KEY {
        return Some((VAULTS.to_string(), None));
    }
    if key == LEADERBOARD_STORAGE_KEY {
        return Some((LEADERBOARDS.to_string(), None));
    }
    let mut kinds = ENTRY_FILES.iter();
    let (rest, file) = kinds.find_map(|(start, file)| Some((key.strip_prefix(start)?, file)))?;
    let (id, entry) = rest.split_once(':')?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    let good = !id.is_empty() && id.len() <= 64 && id.bytes().all(plain);
    good.then(|| (format!("{file}{id}"), Some(entry)))
}

fn read_plugin(text: &str) -> Result<PluginFile, String> {
    let root = JsonParser::parse(text)?;
    let object = root.as_object().ok_or("not a JSON object")?;
    let mut file = PluginFile::default();
    for (key, value) in object {
        let value = value.as_str().ok_or("a value is not a text")?;
        file.bytes += key.len() + value.len();
        file.entries.insert(key.clone(), value.to_string());
    }
    Ok(file)
}

impl DataDirStorage {
    /// Reads what is in `root`. Never fails: a folder that is not there is made at the first
    /// write, a broken file gets the ending `.broken` and a warning.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        let mut storage = Self {
            root: root.into(),
            plugins: BTreeMap::new(),
            whole: BTreeMap::new(),
            changed: BTreeMap::new(),
            locked: BTreeSet::new(),
            lock: Lock::None,
            last_write: None,
            writer: None,
        };
        let Ok(dir) = std::fs::read_dir(&storage.root) else {
            return storage;
        };
        storage.take_lock();
        for path in dir.flatten().map(|e| e.path()) {
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("");
            if path.extension().is_some_and(|e| e == "json") && !name.is_empty() {
                let name = name.to_string();
                storage.read(&name, &path);
            }
        }
        storage
    }

    /// False when another server saves in this folder.
    fn take_lock(&mut self) -> bool {
        if matches!(self.lock, Lock::None) {
            let file = std::fs::create_dir_all(&self.root)
                .and_then(|()| File::create(self.root.join(LOCK)));
            // A disk without locks, or one that is full: the writing itself says what is wrong.
            let Ok(file) = file else { return true };
            self.lock = match file.try_lock() {
                Err(TryLockError::WouldBlock) => {
                    warn!(
                        "another server is running with {}: what plugins store here is NOT saved. \
                         Start each server in a folder of its own",
                        self.root.display()
                    );
                    Lock::Other
                }
                Ok(()) | Err(TryLockError::Error(_)) => Lock::Held(file),
            };
        }
        !matches!(self.lock, Lock::Other)
    }

    fn read(&mut self, name: &str, path: &Path) {
        let has_entries = ENTRY_FILES.iter().any(|(_, file)| name.starts_with(file));
        if !has_entries && ![VAULTS, LEADERBOARDS].contains(&name) {
            return;
        }
        let res = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
            .and_then(|text| {
                if has_entries {
                    let file = read_plugin(&text)?;
                    if !matches!(self.lock, Lock::Other) {
                        self.send(Job::Known(path.to_path_buf(), file.entries.clone()));
                    }
                    self.plugins.insert(name.to_string(), file);
                } else {
                    if name == VAULTS {
                        NVaultStore::default().load_json(&text)?;
                    } else {
                        LeaderboardStore::default().load_json(&text)?;
                    }
                    self.whole.insert(name.to_string(), text);
                }
                Ok(())
            });
        let Err(err) = res else {
            return;
        };
        let ours = !matches!(self.lock, Lock::Other);
        let aside = (0..if ours { 100 } else { 0 })
            .map(|n| path.with_extension(format!("json.broken{n}")))
            .find(|p| !p.exists());
        let moved = aside.filter(|aside| std::fs::rename(path, aside).is_ok());
        match moved {
            Some(aside) => warn!(
                "{} cannot be read ({err}); it is now {} and starts empty",
                path.display(),
                aside.display()
            ),
            None => {
                self.locked.insert(name.to_string());
                warn!(
                    "{} cannot be read ({err}); it stays as it is, and nothing is saved there",
                    path.display()
                );
            }
        }
    }

    fn send(&mut self, job: Job) {
        let writer = self.writer.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let thread = std::thread::spawn(move || write_files(&rx));
            (tx, thread)
        });
        let _ = writer.0.send(job);
    }
}

impl ConfigStorage for DataDirStorage {
    fn load(&self, key: &str) -> Option<String> {
        match place(key) {
            Some((file, Some(entry))) => self.plugins.get(&file)?.entries.get(entry).cloned(),
            Some((file, None)) => self.whole.get(&file).cloned(),
            None => self.whole.get(key).cloned(),
        }
    }

    fn save(&mut self, key: &str, value: &str) -> Result<(), String> {
        let Some((file, entry)) = place(key) else {
            self.whole.insert(key.to_string(), value.to_string());
            return Ok(());
        };
        if let Some(entry) = entry {
            let plugin = self.plugins.entry(file.clone()).or_default();
            let old = plugin.entries.get(entry);
            if old.is_some_and(|old| old == value) {
                return Ok(());
            }
            let before = old.map_or(0, |old| entry.len() + old.len());
            let bytes = plugin.bytes - before + entry.len() + value.len();
            if bytes > MAX_PLUGIN_BYTES {
                return Err(format!("a plugin may store {MAX_PLUGIN_BYTES} bytes"));
            }
            plugin.bytes = bytes;
            plugin.entries.insert(entry.to_string(), value.to_string());
            let changed = self.changed.entry(file).or_default();
            changed.insert(entry.to_string());
        } else {
            self.whole.insert(file.clone(), value.to_string());
            self.changed.entry(file).or_default();
        }
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Result<(), String> {
        match place(key) {
            Some((file, Some(entry))) => {
                if let Some(plugin) = self.plugins.get_mut(&file)
                    && let Some(old) = plugin.entries.remove(entry)
                {
                    plugin.bytes -= entry.len() + old.len();
                    let changed = self.changed.entry(file).or_default();
                    changed.insert(entry.to_string());
                }
            }
            Some((file, None)) => {
                self.whole.insert(file.clone(), "{}".to_string());
                self.changed.entry(file).or_default();
            }
            None => {
                self.whole.remove(key);
            }
        }
        Ok(())
    }

    fn ready(&self) -> bool {
        self.last_write.is_none_or(|at| at.elapsed() >= WRITE_EVERY)
    }

    fn flush(&mut self, wait: bool) {
        if !self.changed.is_empty() && (wait || self.ready()) {
            if !self.take_lock() {
                self.changed.clear();
                return;
            }
            for (file, entries) in std::mem::take(&mut self.changed) {
                if self.locked.contains(&file) {
                    continue;
                }
                let path = self.root.join(format!("{file}.json"));
                let job = match self.plugins.get(&file) {
                    Some(plugin) => {
                        let now = |k: String| {
                            let value = plugin.entries.get(&k).cloned();
                            (k, value)
                        };
                        Job::Entries(path, entries.into_iter().map(now).collect())
                    }
                    None => Job::Write(path, self.whole.get(&file).cloned().unwrap_or_default()),
                };
                self.send(job);
            }
            self.last_write = Some(Instant::now());
        }
        if wait && self.writer.is_some() {
            let (tx, rx) = channel();
            self.send(Job::Done(tx));
            let _ = rx.recv();
        }
    }
}

impl Drop for DataDirStorage {
    fn drop(&mut self) {
        self.flush(true);
        if let Some((tx, thread)) = self.writer.take() {
            drop(tx);
            let _ = thread.join();
        }
    }
}

/// Puts `text` in the place of the file `path`: at every moment either the old or the new one
/// is there as a whole.
fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension(format!("json.new{}", std::process::id()));
    let mut file = std::fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&new, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// The writing thread. What could not be written is tried again until it works or something
/// newer comes; the warning comes once per trouble.
fn write_files(jobs: &Receiver<Job>) {
    let mut failed: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut files: BTreeMap<PathBuf, BTreeMap<String, String>> = BTreeMap::new();
    let mut warned = false;
    let mut write =
        |path: PathBuf, text: String, failed: &mut BTreeMap<PathBuf, String>| match replace_file(
            &path, &text,
        ) {
            Ok(()) => {
                failed.remove(&path);
                warned &= !failed.is_empty();
            }
            Err(err) => {
                if !warned {
                    warn!("{} cannot be written: {err}; trying again", path.display());
                    warned = true;
                }
                failed.insert(path, text);
            }
        };
    loop {
        match jobs.recv_timeout(Duration::from_secs(5)) {
            Ok(Job::Write(path, text)) => write(path, text, &mut failed),
            Ok(Job::Known(path, entries)) => {
                files.insert(path, entries);
            }
            Ok(Job::Entries(path, changes)) => {
                let file = files.entry(path.clone()).or_default();
                for (key, value) in changes {
                    match value {
                        Some(value) => file.insert(key, value),
                        None => file.remove(&key),
                    };
                }
                let value = |(k, v): (&String, &String)| (k.clone(), JsonValue::Str(v.clone()));
                let all = JsonValue::Object(file.iter().map(value).collect());
                write(path, all.to_string_pretty(), &mut failed);
            }
            Ok(Job::Done(tx)) => {
                for (path, text) in failed.clone() {
                    write(path, text, &mut failed);
                }
                let _ = tx.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                for (path, text) in failed.clone() {
                    write(path, text, &mut failed);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("cs16-data-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
        fn files(&self) -> Vec<String> {
            let dir = std::fs::read_dir(&self.0);
            let mut names: Vec<String> = dir
                .map(|d| d.flatten().map(|e| e.file_name().into_string().unwrap()))
                .map(Iterator::collect)
                .unwrap_or_default();
            names.retain(|n| n != LOCK);
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn values_are_there_after_a_restart() {
        let dir = Folder::new("restart");
        let mut st = DataDirStorage::open(&dir.0);
        st.save("mod:con:who \"am\" I", "line 1\nline 2 \u{439}")
            .unwrap();
        st.save("mod:con:gone", "x").unwrap();
        st.remove("mod:con:gone").unwrap();
        st.save(NVAULT_STORAGE_KEY, "{\"version\":1}").unwrap();
        st.save("mod_faults__index", "abc").unwrap();
        st.save("players:con:STEAM_0:1:2 points", "7").unwrap();
        st.save("shared:con:STEAM_0:1:2 points", "8").unwrap();
        assert_eq!(st.load("mod_faults__index").as_deref(), Some("abc"));
        drop(st);
        let files = [
            "players-con.json",
            "plugin-con.json",
            "shared-con.json",
            "vaults.json",
        ];
        assert_eq!(dir.files(), files);
        // The second run changes one entry of a file, the others stay.
        let mut st = DataDirStorage::open(&dir.0);
        st.save("mod:con:second", "run").unwrap();
        drop(st);
        let st = DataDirStorage::open(&dir.0);
        assert_eq!(st.load("mod:con:second").as_deref(), Some("run"));
        let points = |store: &str| st.load(&format!("{store}:con:STEAM_0:1:2 points"));
        assert_eq!(points("players").as_deref(), Some("7"));
        assert_eq!(points("shared").as_deref(), Some("8"));
        let kept = st.load("mod:con:who \"am\" I");
        assert_eq!(kept.as_deref(), Some("line 1\nline 2 \u{439}"));
        assert_eq!(st.load("mod:con:gone"), None);
        assert_eq!(
            st.load(NVAULT_STORAGE_KEY).as_deref(),
            Some("{\"version\":1}")
        );
    }

    #[test]
    fn only_one_server_saves_in_a_folder() {
        let dir = Folder::new("two");
        let mut first = DataDirStorage::open(&dir.0);
        first.save("mod:con:who", "first").unwrap();
        first.flush(true);
        let mut second = DataDirStorage::open(&dir.0);
        assert_eq!(second.load("mod:con:who").as_deref(), Some("first"));
        second.save("mod:con:who", "second").unwrap();
        assert_eq!(second.load("mod:con:who").as_deref(), Some("second"));
        drop(second);
        drop(first);
        let mut third = DataDirStorage::open(&dir.0);
        assert_eq!(third.load("mod:con:who").as_deref(), Some("first"));
        third.save("mod:con:who", "third").unwrap();
        drop(third);
        let last = DataDirStorage::open(&dir.0);
        assert_eq!(last.load("mod:con:who").as_deref(), Some("third"));
    }

    #[test]
    fn a_broken_file_is_put_aside_and_the_others_are_read() {
        let dir = Folder::new("broken");
        let mut st = DataDirStorage::open(&dir.0);
        st.save("mod:good:k", "v").unwrap();
        drop(st);
        std::fs::write(dir.0.join("plugin-bad.json"), "{\"k\": \"v").unwrap();
        std::fs::write(dir.0.join("leaderboards.json"), [0xFF, 0xFE, 0]).unwrap();
        let mut st = DataDirStorage::open(&dir.0);
        assert_eq!(st.load("mod:good:k").as_deref(), Some("v"));
        assert_eq!(st.load("mod:bad:k"), None);
        st.save("mod:bad:k", "new").unwrap();
        drop(st);
        let old = std::fs::read_to_string(dir.0.join("plugin-bad.json.broken0")).unwrap();
        assert_eq!(old, "{\"k\": \"v");
        assert!(dir.0.join("leaderboards.json.broken0").is_file());
        let st = DataDirStorage::open(&dir.0);
        assert_eq!(st.load("mod:bad:k").as_deref(), Some("new"));
    }

    #[test]
    fn a_plugin_that_stores_all_the_time_writes_seldom() {
        let dir = Folder::new("hot");
        let mut st = DataDirStorage::open(&dir.0);
        st.save("mod:hot:n", "first").unwrap();
        st.flush(false);
        assert!(!st.ready());
        for n in 0..10_000 {
            st.save("mod:hot:n", &n.to_string()).unwrap();
            st.flush(false);
        }
        // Only the first one went out.
        let (tx, rx) = channel();
        st.send(Job::Done(tx));
        rx.recv().unwrap();
        let text = std::fs::read_to_string(dir.0.join("plugin-hot.json")).unwrap();
        assert!(text.contains("first"), "{text}");
        drop(st);
        let st = DataDirStorage::open(&dir.0);
        assert_eq!(st.load("mod:hot:n").as_deref(), Some("9999"));
    }

    #[test]
    fn a_plugin_cannot_fill_the_disk() {
        let dir = Folder::new("full");
        let mut st = DataDirStorage::open(&dir.0);
        let big = "x".repeat(MAX_PLUGIN_BYTES / 2);
        st.save("mod:big:a", &big).unwrap();
        assert!(st.save("mod:big:b", &big).is_err());
        st.save("mod:big:a", "small").unwrap();
        st.save("mod:big:b", &big).unwrap();
        st.changed.clear();
    }

    #[test]
    fn no_key_leaves_the_folder() {
        for key in [
            "players:../x:k",
            "mod:../x:k",
            "mod:a/b:k",
            "mod::k",
            "mod:A:k",
            "mod:c.d:k",
        ] {
            assert_eq!(place(key), None, "{key}");
        }
    }
}
