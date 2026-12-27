//! `file.inc`, the logs, `vault.inc` and the clock. Plugins see the game folder as the original
//! shows it, but only write below the folders the server gave to AMXX.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use cs_engine::logging::unix_to_datetime;

use crate::containers::{Handles, read_cells, write_cells};
use crate::natives::AmxxHostState;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const AMXX_DIR: &str = "addons/amxmodx";
/// Largest file a plugin may open.
/// How many empty lines `write_file` puts before a line far behind the end.
const MAX_NEW_LINES: usize = 1 << 16;
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// Where the paths of the plugins lead to.
#[derive(Debug, Clone, Default)]
pub struct AmxxFs {
    /// Stands for `addons/amxmodx`.
    pub base: Option<PathBuf>,
    /// Everything else a plugin writes goes here.
    pub game: Option<PathBuf>,
    /// Game folders that are only read.
    pub read_only: Vec<PathBuf>,
}

impl AmxxFs {
    /// The folder `addons/amxmodx` itself, inside a game folder or alone.
    pub fn from_base(base: impl Into<PathBuf>) -> Self {
        let base = base.into();
        let game = match (base.file_name(), base.parent()) {
            (Some(a), Some(up))
                if a == "amxmodx" && up.file_name().is_some_and(|n| n == "addons") =>
            {
                up.parent().map(Path::to_path_buf)
            }
            _ => None,
        };
        Self {
            game: game.or_else(|| Some(base.clone())),
            base: Some(base),
            read_only: Vec::new(),
        }
    }

    /// The path below the game folder; `None` when it would lead out of it.
    fn clean(path: &str) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        for part in path.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                p if p.contains(':') => return None,
                p => parts.push(p),
            }
        }
        Some(parts.join("/"))
    }

    fn in_base(rel: &str) -> Option<&str> {
        let head = rel.get(..AMXX_DIR.len())?;
        let rest = &rel[AMXX_DIR.len()..];
        (head.eq_ignore_ascii_case(AMXX_DIR) && (rest.is_empty() || rest.starts_with('/')))
            .then(|| rest.trim_start_matches('/'))
    }

    /// The file to write for a path of a plugin.
    pub fn write_path(&self, path: &str) -> Option<PathBuf> {
        let rel = Self::clean(path)?;
        match Self::in_base(&rel) {
            Some(rest) => Some(self.base.as_ref()?.join(rest)),
            None => Some(self.game.as_ref()?.join(rel)),
        }
    }

    /// Every place a path can be read from, the plugins' own files first.
    fn candidates(&self, path: &str) -> Vec<PathBuf> {
        let Some(rel) = Self::clean(path) else {
            return Vec::new();
        };
        let own = self.write_path(path);
        let game = self.read_only.iter().map(|d| d.join(&rel));
        own.into_iter().chain(game).collect()
    }

    pub fn read_path(&self, path: &str) -> Option<PathBuf> {
        self.candidates(path).into_iter().find(|p| p.is_file())
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let p = self.read_path(path)?;
        if fs::metadata(&p).ok()?.len() > MAX_FILE {
            return None;
        }
        fs::read(p).ok()
    }

    /// The files of a folder, sorted.
    pub(crate) fn names(&self, path: &str) -> Vec<String> {
        let all = self
            .dir(path)
            .and_then(|d| list_dir(&d))
            .unwrap_or_default();
        let files = all.into_iter().filter(|(_, kind)| *kind == FILE_FILE);
        files.map(|(name, _)| name).collect()
    }

    fn dir(&self, path: &str) -> Option<PathBuf> {
        self.candidates(path).into_iter().find(|p| p.is_dir())
    }

    /// Adds a line to a file, making its folder when it is missing.
    pub(crate) fn append(&self, path: &str, line: &str) -> bool {
        let Some(p) = self.write_path(path) else {
            return false;
        };
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .and_then(|mut f| writeln!(f, "{line}"))
            .is_ok()
    }
}

/// An open file: read from memory, written through.
#[derive(Debug)]
pub(crate) struct OpenFile {
    data: Vec<u8>,
    pos: usize,
    eof: bool,
    readable: bool,
    append: bool,
    disk: Option<fs::File>,
}

impl OpenFile {
    /// `ungetc`; false when there is no byte before the position.
    fn unget(&mut self, byte: u8) -> bool {
        let before = self.pos.checked_sub(1).filter(|_| self.readable);
        let Some((at, old)) = before.and_then(|at| Some((at, self.data.get_mut(at)?))) else {
            return false;
        };
        *old = byte;
        self.pos = at;
        self.eof = false;
        true
    }

    fn open(fs_: &AmxxFs, path: &str, mode: &str) -> Option<Self> {
        let plus = mode.contains('+');
        let kind = mode.bytes().next()?;
        let old = if kind == b'w' {
            Vec::new()
        } else {
            fs_.read(path).or((kind == b'a').then(Vec::new))?
        };
        let writes = kind != b'r' || plus;
        let disk = if writes {
            let p = fs_.write_path(path)?;
            if !p.exists() || kind == b'w' {
                // A file that is only in the game's own folder is copied before it is changed.
                fs::write(&p, &old).ok()?;
            }
            Some(fs::OpenOptions::new().read(true).write(true).open(p).ok()?)
        } else {
            None
        };
        let mut data = old;
        // Text mode only reads differently: a line of a Windows file ends like any other.
        if !writes && !mode.contains('b') && data.contains(&b'\r') {
            let mut out = Vec::with_capacity(data.len());
            for (i, &b) in data.iter().enumerate() {
                if b != b'\r' || data.get(i + 1) != Some(&b'\n') {
                    out.push(b);
                }
            }
            data = out;
        }
        Some(Self {
            pos: if kind == b'a' { data.len() } else { 0 },
            data,
            eof: false,
            readable: kind == b'r' || plus,
            append: kind == b'a',
            disk,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> usize {
        let Some(disk) = &mut self.disk else {
            return 0;
        };
        if self.append {
            self.pos = self.data.len();
        }
        let ok = disk
            .seek(SeekFrom::Start(self.pos as u64))
            .and_then(|_| disk.write_all(bytes));
        if ok.is_err() {
            return 0;
        }
        let end = self.pos + bytes.len();
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
        bytes.len()
    }

    /// The next bytes, at most `n`; asking for more than there is sets the end mark.
    fn take(&mut self, n: usize) -> &[u8] {
        if !self.readable {
            return &[];
        }
        let from = self.pos.min(self.data.len());
        let to = (from + n).min(self.data.len());
        self.eof |= to - from < n;
        self.pos = to;
        &self.data[from..to]
    }

    /// `fgets`: up to and with the line end.
    fn line(&mut self, max: usize) -> Vec<u8> {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let n = rest
            .iter()
            .position(|&b| b == b'\n')
            .map_or(max, |i| (i + 1).min(max));
        self.take(n).to_vec()
    }

    fn seek(&mut self, offset: i32, whence: i32) -> bool {
        let base = match whence {
            0 => 0,
            1 => self.pos as i64,
            2 => self.data.len() as i64,
            _ => return false,
        };
        let Ok(to) = usize::try_from(base + i64::from(offset)) else {
            return false;
        };
        self.pos = to.min(MAX_FILE as usize);
        self.eof = false;
        true
    }
}

#[derive(Debug)]
pub(crate) struct OpenDir {
    entries: Vec<(String, i32)>,
    pos: usize,
}

const FILE_DIRECTORY: i32 = 1;
const FILE_FILE: i32 = 2;

fn list_dir(dir: &Path) -> Option<Vec<(String, i32)>> {
    let mut v = vec![
        (".".to_string(), FILE_DIRECTORY),
        ("..".to_string(), FILE_DIRECTORY),
    ];
    let mut names: Vec<_> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| {
            let kind = if e.path().is_dir() {
                FILE_DIRECTORY
            } else {
                FILE_FILE
            };
            (e.file_name().to_string_lossy().into_owned(), kind)
        })
        .collect();
    names.sort();
    v.append(&mut names);
    Some(v)
}

/// Open files, folders and the vault of the plugins.
#[derive(Debug)]
pub(crate) struct FileStore {
    files: Handles<OpenFile>,
    dirs: Handles<OpenDir>,
    vault: Option<BTreeMap<String, String>>,
}

impl Default for FileStore {
    fn default() -> Self {
        Self {
            files: Handles::new("file"),
            dirs: Handles::new("directory"),
            vault: None,
        }
    }
}

const VAULT: &str = "addons/amxmodx/data/vault.ini";

/// Seconds since 1970.
pub fn unix_now() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::SystemTime;
    #[cfg(target_arch = "wasm32")]
    use web_time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Days since 1970 of a date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Seconds the server's time zone is ahead of UTC at a time.
fn zone(t: i64) -> i64 {
    let local = chrono::DateTime::from_timestamp(t, 0).map(|t| t.with_timezone(&chrono::Local));
    local.map_or(0, |l| i64::from(l.offset().local_minus_utc()))
}

/// The time a clock of the server's time zone shows, as seconds of a day count.
pub(crate) fn clock(t: i64) -> i64 {
    t + zone(t)
}

/// [`clock`] backwards (C `mktime`).
fn from_clock(shown: i64) -> i64 {
    shown - zone(shown - zone(shown))
}

/// C `strftime` of the local time.
pub(crate) fn strftime(fmt: &str, t: i64) -> String {
    format_clock(fmt, clock(t), zone(t))
}

fn format_clock(fmt: &str, t: i64, zone: i64) -> String {
    let (y, mo, d, h, mi, s) = unix_to_datetime(t);
    let days = t.div_euclid(86_400);
    let wday = (days + 4).rem_euclid(7);
    let yday = days - days_from_civil(y, 1, 1);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let mut out = String::new();
    let mut it = fmt.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(mut k) = it.next() else {
            break;
        };
        if k == '#' || k == '-' {
            k = it.next().unwrap_or('%');
        }
        out += &match k {
            'a' => DAYS[wday as usize][..3].to_string(),
            'A' => DAYS[wday as usize].to_string(),
            'b' | 'h' => MONTHS[mo as usize - 1][..3].to_string(),
            'B' => MONTHS[mo as usize - 1].to_string(),
            'c' => format_clock("%a %b %d %H:%M:%S %Y", t, zone),
            'C' => format!("{:02}", y / 100),
            'd' => format!("{d:02}"),
            'D' | 'x' => format_clock("%m/%d/%y", t, zone),
            'e' => format!("{d:2}"),
            'F' => format_clock("%Y-%m-%d", t, zone),
            'H' => format!("{h:02}"),
            'I' => format!("{h12:02}"),
            'j' => format!("{:03}", yday + 1),
            'm' => format!("{mo:02}"),
            'M' => format!("{mi:02}"),
            'n' => "\n".to_string(),
            'p' => if h < 12 { "AM" } else { "PM" }.to_string(),
            'r' => format_clock("%I:%M:%S %p", t, zone),
            'R' => format_clock("%H:%M", t, zone),
            's' => (t - zone).to_string(),
            'S' => format!("{s:02}"),
            't' => "\t".to_string(),
            'T' | 'X' => format_clock("%H:%M:%S", t, zone),
            'u' => if wday == 0 { 7 } else { wday }.to_string(),
            'U' => format!("{:02}", (yday + 7 - wday) / 7),
            'w' => wday.to_string(),
            'W' => format!("{:02}", (yday + 7 - (wday + 6) % 7) / 7),
            'y' => format!("{:02}", y.rem_euclid(100)),
            'Y' => y.to_string(),
            'z' | 'Z' => {
                let sign = if zone < 0 { '-' } else { '+' };
                format!("{sign}{:02}{:02}", zone.abs() / 3600, zone.abs() / 60 % 60)
            }
            '%' => "%".to_string(),
            other => other.to_string(),
        };
    }
    out
}

/// The last second of the year 9999, in UTC and on the clock of the server. Later there is no date.
const LAST: i64 = 253_402_300_799;

/// What the clock of the server shows at a time that has a date.
fn dated(t: i64) -> Option<i64> {
    let shown = clock((0..=LAST).contains(&t).then_some(t)?);
    (shown <= LAST).then_some(shown)
}

/// Year, month, day, hour, minute, second of the server's clock at a time, the day of the week with
/// 0 for Sunday, and the day of the year from 1.
pub fn local_time(t: i64) -> Option<[i64; 8]> {
    let shown = dated(t)?;
    let (y, mo, d, h, mi, s) = unix_to_datetime(shown);
    let days = shown.div_euclid(86_400);
    let [mo, d, h, mi, s] = [mo, d, h, mi, s].map(i64::from);
    let yday = days - days_from_civil(y, 1, 1) + 1;
    Some([y, mo, d, h, mi, s, (days + 4).rem_euclid(7), yday])
}

/// `format_time`: C `strftime` of the server's clock at a time.
pub fn format_time(fmt: &str, t: i64) -> Option<String> {
    dated(t).map(|_| strftime(fmt, t))
}

/// `parse_time`: the time that `text` says, read by `fmt`; what it does not say is as at `base`.
pub fn parse_time(text: &str, fmt: &str, base: i64) -> Option<i64> {
    let base = dated(base)?;
    let shown = strptime(text, fmt, base).filter(|t| (0..=LAST).contains(t))?;
    Some(from_clock(shown))
}

/// C `strptime`; what the text does not say comes from `base`.
fn strptime(text: &str, fmt: &str, base: i64) -> Option<i64> {
    let (mut y, mut mo, mut d, mut h, mut mi, mut s) = {
        let (y, mo, d, h, mi, s) = unix_to_datetime(base);
        (
            y,
            i64::from(mo),
            i64::from(d),
            i64::from(h),
            i64::from(mi),
            i64::from(s),
        )
    };
    let mut pm = None;
    let mut rest = text;
    fn number(rest: &mut &str, max: usize) -> Option<i64> {
        *rest = rest.trim_start();
        let n = rest
            .bytes()
            .take(max)
            .take_while(u8::is_ascii_digit)
            .count();
        let v = rest.get(..n)?.parse().ok()?;
        *rest = &rest[n..];
        Some(v)
    }
    fn word(rest: &mut &str, list: &[&str]) -> Option<i64> {
        for (i, name) in list.iter().enumerate() {
            for w in [*name, &name[..3.min(name.len())]] {
                if rest
                    .get(..w.len())
                    .is_some_and(|r| r.eq_ignore_ascii_case(w))
                {
                    *rest = &rest[w.len()..];
                    return Some(i as i64);
                }
            }
        }
        None
    }
    let expanded = fmt
        .replace("%T", "%H:%M:%S")
        .replace("%R", "%H:%M")
        .replace("%D", "%m/%d/%y")
        .replace("%F", "%Y-%m-%d");
    let mut it = expanded.chars();
    while let Some(c) = it.next() {
        if c.is_whitespace() {
            rest = rest.trim_start();
            continue;
        }
        if c != '%' {
            rest = rest.strip_prefix(c)?;
            continue;
        }
        match it.next()? {
            'Y' => y = number(&mut rest, 4)?,
            'y' => {
                let v = number(&mut rest, 2)?;
                y = v + if v < 69 { 2000 } else { 1900 };
            }
            'm' => mo = number(&mut rest, 2)?,
            'd' | 'e' => d = number(&mut rest, 2)?,
            'H' | 'k' => h = number(&mut rest, 2)?,
            'I' | 'l' => h = number(&mut rest, 2)? % 12,
            'M' => mi = number(&mut rest, 2)?,
            'S' => s = number(&mut rest, 2)?,
            'p' => pm = Some(word(&mut rest, &["AM", "PM"])? == 1),
            'b' | 'B' | 'h' => mo = word(&mut rest, &MONTHS)? + 1,
            'a' | 'A' => {
                word(&mut rest, &DAYS)?;
            }
            's' => return number(&mut rest, 12),
            'n' | 't' => rest = rest.trim_start(),
            '%' => rest = rest.strip_prefix('%')?,
            _ => return None,
        }
    }
    if pm == Some(true) {
        h += 12;
    }
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s)
}

fn write_parts(vm: &mut PawnVm, p: i32, parts: [u32; 3]) -> Result<i32, AmxError> {
    for (i, part) in parts.into_iter().enumerate() {
        vm.write_cell(vm.param(p, i + 1)?, part as i32)?;
    }
    Ok(unix_now() as i32)
}

/// Lines kept for `amx_logs()`.
const MAX_LOG_LINES: usize = 4096;

fn keep(list: &mut Vec<String>, line: String) {
    if list.len() >= MAX_LOG_LINES {
        list.drain(..MAX_LOG_LINES / 2);
    }
    list.push(line);
}

impl AmxxHostState {
    pub fn set_fs(&mut self, fs: AmxxFs) {
        self.fs = fs;
    }

    pub fn fs(&self) -> &AmxxFs {
        &self.fs
    }

    fn log_line(text: &str) -> String {
        format!("L {}: {text}", strftime("%m/%d/%Y - %H:%M:%S", unix_now()))
    }

    /// `server_print`: a line of the server console.
    pub(crate) fn print_console(&mut self, text: &str) {
        tracing::info!(target: "amxx", "{text}");
        keep(&mut self.server_prints, text.to_string());
    }

    /// A line for AMXX's own log (`logs/LYYYYMMDD.log`).
    pub(crate) fn log(&mut self, text: &str) {
        tracing::info!(target: "amxx_log", "{text}");
        if self.fs.base.is_some() {
            let dir = self.logs_dir();
            let name = strftime("L%Y%m%d.log", unix_now());
            self.fs
                .append(&format!("{dir}/{name}"), &Self::log_line(text));
        }
    }

    /// A line for the error log (`logs/error_YYYYMMDD.log`) and the server console.
    pub(crate) fn log_error(&mut self, text: &str) {
        tracing::error!(target: "amxx_log", "{text}");
        if self.fs.base.is_some() {
            let dir = self.logs_dir();
            let name = strftime("error_%Y%m%d.log", unix_now());
            self.fs
                .append(&format!("{dir}/{name}"), &Self::log_line(text));
        }
        keep(&mut self.error_logs, text.to_string());
    }

    fn logs_dir(&self) -> String {
        let set = self.localinfo.get("amxx_logs").cloned();
        set.unwrap_or_else(|| format!("{AMXX_DIR}/logs"))
    }

    /// Lines of the error log since the start.
    pub fn error_logs(&self) -> &[String] {
        &self.error_logs
    }

    pub fn set_localinfo(&mut self, key: &str, value: &str) {
        self.localinfo.insert(key.to_string(), value.to_string());
    }

    fn vault(&mut self) -> &mut BTreeMap<String, String> {
        let fs = &self.fs;
        self.files.vault.get_or_insert_with(|| {
            let text = fs.read(VAULT).unwrap_or_default();
            String::from_utf8_lossy(&text)
                .lines()
                .filter(|l| !l.starts_with(';'))
                .filter_map(|l| l.split_once(' '))
                .map(|(k, v)| (k.to_string(), v.trim_end().to_string()))
                .collect()
        })
    }

    fn save_vault(&mut self) {
        let mut text = "; Don't modify!\n".to_string();
        for (k, v) in self.vault() {
            text += &format!("{k} {v}\n");
        }
        if let Some(p) = self.fs.write_path(VAULT) {
            if let Some(dir) = p.parent() {
                let _ = fs::create_dir_all(dir);
            }
            if let Err(e) = fs::write(&p, text) {
                self.log_error(&format!("[AMXX] Could not write the vault: {e}"));
            }
        }
    }
}

fn file<'s>(
    s: &'s mut AmxxHostState,
    vm: &PawnVm,
    p: i32,
    index: usize,
) -> Result<&'s mut OpenFile, AmxError> {
    s.files.files.get(vm.param(p, index)?)
}

fn put(vm: &mut PawnVm, p: i32, out: usize, s: &[u8]) -> Res {
    let addr = vm.param(p, out)?;
    let max = vm.param(p, out + 1)?.max(0) as usize;
    Ok(vm.set_bytes(addr, s, max)? as i32)
}

fn put_ref(vm: &mut PawnVm, p: i32, index: usize, v: i32) -> Result<(), AmxError> {
    if vm.param_count(p)? >= index {
        let a = vm.param(p, index)?;
        vm.write_cell(a, v)?;
    }
    Ok(())
}

/// Little-endian value of one, two or four bytes, sign-extended.
fn signed(b: &[u8]) -> i32 {
    match *b {
        [a] => i32::from(a as i8),
        [a, b] => i32::from(i16::from_le_bytes([a, b])),
        [a, b, c, d] => i32::from_le_bytes([a, b, c, d]),
        _ => 0,
    }
}

fn check_block(mode: i32) -> Result<usize, AmxError> {
    match mode {
        1 | 2 | 4 => Ok(mode as usize),
        _ => Err(AmxError::Native(format!("Invalid block size: {mode}"))),
    }
}

fn read_int(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, size: usize, mask: u32) -> Res {
    let b = file(s, vm, p, 1)?.take(size);
    if b.len() < size {
        return Ok(0);
    }
    let v = signed(b) & mask as i32;
    let out = vm.param(p, 2)?;
    vm.write_cell(out, v)?;
    Ok(1)
}

fn write_int(s: &mut AmxxHostState, vm: &PawnVm, p: i32, size: usize) -> Res {
    let v = vm.param(p, 2)?.to_le_bytes();
    Ok(i32::from(file(s, vm, p, 1)?.write(&v[..size]) == size))
}

fn delete_file(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32) -> Res {
    let path = s.fs.write_path(&vm.param_string(p, 1)?);
    Ok(i32::from(path.is_some_and(|p| fs::remove_file(p).is_ok())))
}

fn next_entry(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, handle: i32) -> Res {
    let dir = s.files.dirs.get(handle)?;
    let Some((name, kind)) = dir.entries.get(dir.pos).cloned() else {
        return Ok(0);
    };
    dir.pos += 1;
    put(vm, p, 2, name.as_bytes())?;
    put_ref(vm, p, 4, kind)?;
    Ok(1)
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("read_dir", |s, vm, p| {
        let Some(list) = s.fs.dir(&vm.param_string(p, 1)?).and_then(|d| list_dir(&d)) else {
            return Ok(0);
        };
        let pos = vm.param(p, 2)?.max(0) as usize;
        let Some((name, _)) = list.get(pos) else {
            return Ok(0);
        };
        let n = put(vm, p, 3, name.as_bytes())?;
        put_ref(vm, p, 5, n)?;
        Ok(pos as i32 + 1)
    }),
    ("read_file", |s, vm, p| {
        let path = vm.param_string(p, 1)?;
        let Some(data) = s.fs.read(&path) else {
            return Err(AmxError::Native(format!("Couldn't read file \"{path}\"")));
        };
        let line = vm.param(p, 2)?.max(0) as usize;
        let mut lines: Vec<&[u8]> = data.split(|&b| b == b'\n').collect();
        if lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let Some(text) = lines.get(line) else {
            return Ok(0);
        };
        let n = put(vm, p, 3, text.strip_suffix(b"\r").unwrap_or(text))?;
        put_ref(vm, p, 5, n)?;
        Ok(line as i32 + 1)
    }),
    ("write_file", |s, vm, p| {
        let path = vm.param_string(p, 1)?;
        let text = vm.param_bytes(p, 2)?;
        let line = vm.param_or(p, 3, -1)?;
        let error = || AmxError::Native(format!("Couldn't write file \"{path}\""));
        let mut data = s.fs.read(&path).unwrap_or_default();
        if let Ok(line) = usize::try_from(line) {
            data = with_line(&data, line, &text).ok_or_else(error)?;
        } else {
            data.extend_from_slice(&text);
            data.push(b'\n');
        }
        let to = s.fs.write_path(&path).ok_or_else(error)?;
        fs::write(to, data).map_err(|_| error())?;
        Ok(1)
    }),
    ("delete_file", delete_file),
    ("unlink", delete_file),
    ("file_exists", |s, vm, p| {
        Ok(i32::from(s.fs.read_path(&vm.param_string(p, 1)?).is_some()))
    }),
    ("dir_exists", |s, vm, p| {
        Ok(i32::from(s.fs.dir(&vm.param_string(p, 1)?).is_some()))
    }),
    ("rename_file", |s, vm, p| {
        // Without `relative` the paths start one folder up, where the game folder lies.
        let relative = vm.param_or(p, 3, 0)? != 0;
        let below = |t: String| match t.split_once(['/', '\\']) {
            Some((_, rest)) if !relative => rest.to_string(),
            _ => t,
        };
        let from = s.fs.write_path(&below(vm.param_string(p, 1)?));
        let to = s.fs.write_path(&below(vm.param_string(p, 2)?));
        Ok(i32::from(
            from.zip(to).is_some_and(|(a, b)| fs::rename(a, b).is_ok()),
        ))
    }),
    ("file_size", |s, vm, p| {
        let path = vm.param_string(p, 1)?;
        let Some(data) = s.fs.read(&path) else {
            return Ok(-1);
        };
        Ok(match vm.param_or(p, 2, 0)? {
            1 => {
                let n = data.iter().filter(|&&b| b == b'\n').count();
                (n + usize::from(data.last().is_some_and(|&b| b != b'\n'))) as i32
            }
            2 => i32::from(data.last() == Some(&b'\n')),
            _ => data.len() as i32,
        })
    }),
    ("filesize", |s, vm, p| {
        let path = s.format_str(vm, p, 1, 2, None)?;
        let meta = s.fs.read_path(&path).and_then(|p| fs::metadata(p).ok());
        Ok(meta.map_or(-1, |m| m.len() as i32))
    }),
    ("fopen", |s, vm, p| {
        let (path, mode) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        Ok(OpenFile::open(&s.fs, &path, &mode).map_or(0, |f| s.files.files.add(f)))
    }),
    ("fclose", |s, vm, p| {
        Ok(i32::from(s.files.files.remove(vm.param(p, 1)?).is_some()))
    }),
    ("fread", |s, vm, p| {
        let size = check_block(vm.param(p, 3)?)?;
        let b = file(s, vm, p, 1)?.take(size);
        if b.len() < size {
            return Ok(0);
        }
        let v = signed(b);
        let out = vm.param(p, 2)?;
        vm.write_cell(out, v)?;
        Ok(1)
    }),
    ("fread_blocks", |s, vm, p| {
        let size = check_block(vm.param(p, 4)?)?;
        let n = vm.param(p, 3)?.max(0) as usize;
        let cells: Vec<i32> = file(s, vm, p, 1)?
            .take(n.saturating_mul(size))
            .chunks_exact(size)
            .map(signed)
            .collect();
        write_cells(vm, vm.param(p, 2)?, &cells)?;
        Ok(cells.len() as i32)
    }),
    ("fread_raw", |s, vm, p| {
        let size = vm.param(p, 3)?.max(0) as usize;
        let n = vm.param(p, 4)?.max(0) as usize;
        let mut b = file(s, vm, p, 1)?.take(n.saturating_mul(size)).to_vec();
        let read = b.len();
        b.resize(read.next_multiple_of(4), 0);
        let (words, _) = b.as_chunks();
        let cells: Vec<i32> = words.iter().map(|w| i32::from_le_bytes(*w)).collect();
        write_cells(vm, vm.param(p, 2)?, &cells)?;
        Ok(read.checked_div(size).unwrap_or(0) as i32)
    }),
    ("fwrite", |s, vm, p| {
        let size = check_block(vm.param(p, 3)?)?;
        write_int(s, vm, p, size)
    }),
    ("fwrite_blocks", |s, vm, p| {
        let size = check_block(vm.param(p, 4)?)?;
        let cells = read_cells(vm, vm.param(p, 2)?, vm.param(p, 3)?.max(0) as usize)?;
        let mut b = Vec::with_capacity(cells.len() * size);
        for c in cells {
            b.extend_from_slice(&c.to_le_bytes()[..size]);
        }
        Ok((file(s, vm, p, 1)?.write(&b) / size) as i32)
    }),
    ("fwrite_raw", |s, vm, p| {
        // The arguments are the size of a block and the count, as in C.
        let size = vm.param(p, 3)?.max(0) as usize;
        let bytes = size.saturating_mul(vm.param(p, 4)?.max(0) as usize);
        let cells = read_cells(vm, vm.param(p, 2)?, bytes.div_ceil(4))?;
        let mut b: Vec<u8> = cells.iter().flat_map(|c| c.to_le_bytes()).collect();
        b.truncate(bytes);
        let n = file(s, vm, p, 1)?.write(&b);
        Ok(n.checked_div(size).unwrap_or(0) as i32)
    }),
    ("feof", |s, vm, p| Ok(i32::from(file(s, vm, p, 1)?.eof))),
    ("fgets", |s, vm, p| {
        let max = vm.param(p, 3)?.max(0) as usize;
        let line = file(s, vm, p, 1)?.line(max);
        // Nothing is written at the end of the file, like C does.
        if line.is_empty() {
            return Ok(0);
        }
        put(vm, p, 2, &line)
    }),
    ("fputs", |s, vm, p| {
        let mut text = vm.param_bytes(p, 2)?;
        if vm.param_or(p, 3, 0)? != 0 {
            text.push(0);
        }
        let n = file(s, vm, p, 1)?.write(&text);
        Ok(if n == text.len() { 0 } else { -1 })
    }),
    ("fprintf", |s, vm, p| {
        let text = s.format(vm, p, 2, 3, None)?;
        Ok(file(s, vm, p, 1)?.write(&text) as i32)
    }),
    ("fseek", |s, vm, p| {
        let ok = file(s, vm, p, 1)?.seek(vm.param(p, 2)?, vm.param(p, 3)?);
        Ok(i32::from(!ok))
    }),
    ("ftell", |s, vm, p| Ok(file(s, vm, p, 1)?.pos as i32)),
    ("fgetc", |s, vm, p| {
        Ok(file(s, vm, p, 1)?
            .take(1)
            .first()
            .map_or(-1, |&b| i32::from(b)))
    }),
    ("fputc", |s, vm, p| {
        let b = vm.param(p, 2)? as u8;
        let n = file(s, vm, p, 1)?.write(&[b]);
        Ok(if n == 1 { i32::from(b) } else { -1 })
    }),
    ("fungetc", |s, vm, p| {
        let c = vm.param(p, 2)?;
        Ok(if file(s, vm, p, 1)?.unget(c as u8) {
            c
        } else {
            -1
        })
    }),
    ("fflush", |s, vm, p| {
        let f = file(s, vm, p, 1)?;
        let ok = f.disk.as_mut().is_none_or(|d| d.flush().is_ok());
        Ok(if ok { 0 } else { -1 })
    }),
    ("mkdir", |s, vm, p| {
        let dir = s.fs.write_path(&vm.param_string(p, 1)?);
        Ok(if dir.is_some_and(|d| fs::create_dir(d).is_ok()) {
            0
        } else {
            -1
        })
    }),
    ("rmdir", |s, vm, p| {
        let dir = s.fs.write_path(&vm.param_string(p, 1)?);
        Ok(i32::from(dir.is_some_and(|d| fs::remove_dir(d).is_ok())))
    }),
    ("open_dir", |s, vm, p| {
        let Some(entries) = s.fs.dir(&vm.param_string(p, 1)?).and_then(|d| list_dir(&d)) else {
            return Ok(0);
        };
        let handle = s.files.dirs.add(OpenDir { entries, pos: 0 });
        next_entry(s, vm, p, handle)?;
        Ok(handle)
    }),
    ("next_file", |s, vm, p| {
        let handle = vm.param(p, 1)?;
        next_entry(s, vm, p, handle)
    }),
    ("close_dir", |s, vm, p| {
        Ok(i32::from(s.files.dirs.remove(vm.param(p, 1)?).is_some()))
    }),
    ("LoadFileForMe", |s, vm, p| {
        let Some(data) = s.fs.read(&vm.param_string(p, 1)?) else {
            return Ok(-1);
        };
        let n = data.len().min(vm.param(p, 3)?.max(0) as usize);
        let cells: Vec<i32> = data[..n].iter().map(|&b| i32::from(b)).collect();
        write_cells(vm, vm.param(p, 2)?, &cells)?;
        put_ref(vm, p, 4, data.len() as i32)?;
        Ok(n as i32)
    }),
    ("GetFileTime", |s, vm, p| {
        let meta =
            s.fs.read_path(&vm.param_string(p, 1)?)
                .and_then(|f| fs::metadata(f).ok());
        let time = meta.and_then(|m| match vm.param(p, 2) {
            Ok(0) => m.accessed().ok(),
            Ok(1) => m.created().ok(),
            _ => m.modified().ok(),
        });
        let secs = time.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        Ok(secs.map_or(-1, |d| d.as_secs() as i32))
    }),
    ("SetFilePermissions", |s, vm, p| {
        const OWNER_WRITE: i32 = 0x80;
        let read_only = vm.param(p, 2)? & OWNER_WRITE == 0;
        let Some(path) = s.fs.write_path(&vm.param_string(p, 1)?) else {
            return Ok(0);
        };
        let Ok(mut perm) = fs::metadata(&path).map(|m| m.permissions()) else {
            return Ok(0);
        };
        #[cfg(not(unix))]
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(read_only);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = read_only;
            perm.set_mode(vm.param(p, 2)? as u32 & 0o777);
        }
        Ok(i32::from(fs::set_permissions(path, perm).is_ok()))
    }),
    ("FileReadInt8", |s, vm, p| read_int(s, vm, p, 1, u32::MAX)),
    ("FileReadUint8", |s, vm, p| read_int(s, vm, p, 1, 0xFF)),
    ("FileReadInt16", |s, vm, p| read_int(s, vm, p, 2, u32::MAX)),
    ("FileReadUint16", |s, vm, p| read_int(s, vm, p, 2, 0xFFFF)),
    ("FileReadInt32", |s, vm, p| read_int(s, vm, p, 4, u32::MAX)),
    ("FileWriteInt8", |s, vm, p| write_int(s, vm, p, 1)),
    ("FileWriteInt16", |s, vm, p| write_int(s, vm, p, 2)),
    ("FileWriteInt32", |s, vm, p| write_int(s, vm, p, 4)),
    // Logs.
    ("log_amx", |s, vm, p| {
        let text = s.format_str(vm, p, 1, 2, None)?;
        s.log(&format!("[{}] {text}", s.running_file()));
        keep(&mut s.amx_logs, text);
        Ok(0)
    }),
    ("log_to_file", |s, vm, p| {
        let name = vm.param_string(p, 1)?;
        let text = s.format_str(vm, p, 2, 3, None)?;
        let path = if name.contains(['/', '\\']) {
            name
        } else {
            format!("{}/{name}", s.logs_dir())
        };
        tracing::info!(target: "amxx_log", "{text}");
        if s.fs.write_path(&path).is_some_and(|p| !p.exists()) {
            let head = format!("Log file started (file \"{path}\")");
            s.fs.append(&path, &AmxxHostState::log_line(&head));
        }
        Ok(i32::from(
            s.fs.append(&path, &AmxxHostState::log_line(&text)),
        ))
    }),
    // vault.inc
    ("get_vaultdata", |s, vm, p| {
        let v = s
            .vault()
            .get(&vm.param_string(p, 1)?)
            .cloned()
            .unwrap_or_default();
        put(vm, p, 2, v.as_bytes())?;
        Ok(crate::strings::strtol(v.as_bytes(), 10).0)
    }),
    ("set_vaultdata", |s, vm, p| {
        let (k, v) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        s.vault().insert(k, v);
        s.save_vault();
        Ok(1)
    }),
    ("remove_vaultdata", |s, vm, p| {
        s.vault().remove(&vm.param_string(p, 1)?);
        s.save_vault();
        Ok(1)
    }),
    ("vaultdata_exists", |s, vm, p| {
        Ok(i32::from(s.vault().contains_key(&vm.param_string(p, 1)?)))
    }),
    // Clock and server info.
    ("time", |_, vm, p| {
        let (_, _, _, h, m, s) = unix_to_datetime(clock(unix_now()));
        write_parts(vm, p, [h, m, s])
    }),
    ("date", |_, vm, p| {
        let (y, m, d, ..) = unix_to_datetime(clock(unix_now()));
        write_parts(vm, p, [y as u32, m, d])
    }),
    ("get_time", |_, vm, p| {
        let text = strftime(&vm.param_string(p, 1)?, unix_now());
        put(vm, p, 2, text.as_bytes())
    }),
    ("format_time", |_, vm, p| {
        let at = match vm.param_or(p, 4, -1)? {
            -1 => unix_now(),
            t => i64::from(t),
        };
        let text = strftime(&vm.param_string(p, 3)?, at);
        put(vm, p, 1, text.as_bytes())
    }),
    ("parse_time", |_, vm, p| {
        let base = match vm.param_or(p, 3, -1)? {
            -1 => unix_now(),
            t => i64::from(t),
        };
        let (text, fmt) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        match strptime(&text, &fmt, clock(base)) {
            Some(shown) => Ok(from_clock(shown) as i32),
            None => Err(AmxError::Native("Invalid date/time string".into())),
        }
    }),
    ("get_systime", |_, vm, p| {
        Ok((unix_now() + i64::from(vm.param_or(p, 1, 0)?)) as i32)
    }),
];

/// `data` with its line `line` replaced; empty lines fill what is missing before it.
fn with_line(data: &[u8], line: usize, text: &[u8]) -> Option<Vec<u8>> {
    let mut lines: Vec<&[u8]> = data.split(|&b| b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if line > lines.len() + MAX_NEW_LINES {
        return None;
    }
    while lines.len() <= line {
        lines.push(b"");
    }
    lines[line] = text;
    let mut data = lines.join(&b'\n');
    data.push(b'\n');
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_below_the_folders_of_the_server() {
        let mut fs = AmxxFs::from_base("/srv/cstrike/addons/amxmodx");
        fs.read_only.push("/retail".into());
        let p = |s: &str| {
            fs.write_path(s)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        };
        assert_eq!(
            p("addons/amxmodx/configs/a.ini").unwrap(),
            "/srv/cstrike/addons/amxmodx/configs/a.ini"
        );
        assert_eq!(
            p("addons\\amxmodx//./logs").unwrap(),
            "/srv/cstrike/addons/amxmodx/logs"
        );
        assert_eq!(p("maps/x.txt").unwrap(), "/srv/cstrike/maps/x.txt");
        assert_eq!(p("/etc/passwd").unwrap(), "/srv/cstrike/etc/passwd");
        assert_eq!(p("../x"), None);
        assert_eq!(p("a/../../x"), None);
        assert_eq!(p("C:/x"), None);
        assert_eq!(p("a/../b").unwrap(), "/srv/cstrike/b");
    }

    #[test]
    fn lines_are_replaced_and_added_up_to_a_limit() {
        assert_eq!(with_line(b"a\nb\n", 1, b"x").unwrap(), b"a\nx\n");
        assert_eq!(with_line(b"a\n", 2, b"x").unwrap(), b"a\n\nx\n");
        assert_eq!(with_line(b"", 0, b"x").unwrap(), b"x\n");
        assert_eq!(with_line(b"a\n", 2_147_483_646, b"x"), None);
    }

    #[test]
    fn a_byte_goes_back_only_where_one_was_read() {
        let mut f = OpenFile {
            data: b"abcd".to_vec(),
            pos: 2,
            eof: true,
            readable: true,
            append: false,
            disk: None,
        };
        assert!(f.unget(b'X'));
        assert_eq!((f.pos, f.eof, f.data.as_slice()), (1, false, &b"aXcd"[..]));
        f.pos = 1000;
        assert!(!f.unget(b'X'));
        f.pos = 0;
        assert!(!f.unget(b'X'));
    }

    #[test]
    fn dates_go_both_ways() {
        let t = 1_365_071_574; // Thu 2013-04-04 10:32:54
        let text = format_clock("%m/%d/%Y - %H:%M:%S %a %j %I%p %z", t, -5400);
        assert_eq!(text, "04/04/2013 - 10:32:54 Thu 094 10AM -0130");
        assert_eq!(from_clock(clock(t)), t);
        assert_eq!(
            strptime("10:32:54 04/04/2013", "%H:%M:%S %m/%d/%Y", 0),
            Some(t)
        );
        assert_eq!(strptime("10:32", "%H:%M", t), Some(t));
        assert_eq!(strptime("x", "%H:%M", t), None);
    }
}
