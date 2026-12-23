//! What the launcher (`cs16-launcher`) knows apart from its window: it checks the folder of the
//! original, builds the client's argument list, keeps its settings and watches the started client.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use cs_vfs::{Vfs, VfsConfig};

const SETTINGS_FILE: &str = "launcher.cfg";
const GAME_LOG_FILE: &str = "launcher-game.log";
/// Places on the largest server, less the player's own.
pub const MAX_BOTS: u8 = 31;

/// A folder of the original the game can be played from.
pub struct GameFolder {
    /// The Half-Life folder, with `cstrike` and `valve` in it.
    pub root: PathBuf,
    /// The Counter-Strike maps; those of Half-Life itself are left out.
    pub maps: Vec<String>,
    pub vfs: Arc<Vfs>,
}

/// Checks the folder a player typed, pasted, dropped or picked. The error is one line for the window.
pub fn check_folder(input: &str) -> Result<GameFolder, String> {
    // "Copy as path" of the Explorer puts quotes around the path.
    let typed = input.trim().trim_matches('"').trim();
    if typed.is_empty() {
        return Err("Choose the folder of your Counter-Strike 1.6.".into());
    }
    let path = std::path::absolute(typed).map_err(|e| format!("This is not a folder: {e}"))?;
    if !path.exists() {
        return Err("This folder does not exist.".into());
    }
    let root = find_root(&path);
    match (
        root.join("cstrike").is_dir(),
        root.join("valve").is_dir(),
        root.join("hl.exe").is_file(),
    ) {
        (true, true, _) => {}
        (true, false, _) => return Err("valve/ is missing next to cstrike/.".into()),
        (false, true, _) | (false, false, true) => {
            return Err("No cstrike folder here: Counter-Strike is not installed.".into());
        }
        (false, false, false) => {
            return Err("No cstrike folder here. Choose the folder with hl.exe in it.".into());
        }
    }
    // The client's own test, so that both always agree.
    let vfs = Vfs::discover(Some(&root), VfsConfig::default()).map_err(|e| e.to_string())?;
    let half_life = root.join("valve");
    let maps: Vec<String> = vfs
        .list_maps()
        .into_iter()
        .filter(|map| {
            match vfs.resolve(&format!("maps/{map}.bsp")) {
                Some(file) => !file.starts_with(&half_life),
                // In a PAK archive, which does not say whose it is: old copies of Half-Life have
                // their own maps in one.
                None => ["as_", "cs_", "de_", "es_"]
                    .iter()
                    .any(|kind| map.starts_with(kind)),
            }
        })
        .collect();
    if maps.is_empty() {
        return Err("No maps in cstrike/maps.".into());
    }
    Ok(GameFolder {
        root,
        maps,
        vfs: Arc::new(vfs),
    })
}

/// The Half-Life folder for that folder itself, a folder of the game in it, or a file in it.
fn find_root(path: &Path) -> PathBuf {
    let dir = match path.parent() {
        Some(parent) if path.is_file() => parent,
        _ => path,
    };
    let is_game = |name: &str| {
        ["cstrike", "valve", "platform"]
            .iter()
            .any(|game| name.starts_with(game))
    };
    let inside = dir
        .file_name()
        .is_some_and(|name| is_game(&name.to_string_lossy().to_lowercase()));
    let root = match dir.parent() {
        Some(parent)
            if inside && !dir.join("cstrike").is_dir() && parent.join("cstrike").is_dir() =>
        {
            parent
        }
        _ => dir,
    };
    // Without a separator at the end.
    root.components().collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub folder: String,
    pub fullscreen: bool,
    /// `None` is the size of the desktop.
    pub resolution: Option<(u32, u32)>,
    /// `None` is the main menu.
    pub map: Option<String>,
    pub bots: u8,
    pub console: bool,
    pub extra: String,
    pub keep_open: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: String::new(),
            fullscreen: false,
            // The size the client takes by itself.
            resolution: Some((1280, 720)),
            map: None,
            bots: 9,
            console: false,
            extra: String::new(),
            keep_open: false,
        }
    }
}

impl Options {
    /// Reads the settings file; what is missing or broken keeps its default.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(SETTINGS_FILE)).map_or_else(
            |_| Self::default(),
            |bytes| Self::parse(&String::from_utf8_lossy(&bytes)),
        )
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(SETTINGS_FILE), self.to_text())
    }

    fn parse(text: &str) -> Self {
        let mut options = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "folder" => options.folder = value.into(),
                "fullscreen" => read_flag(value, &mut options.fullscreen),
                "resolution" if value == "desktop" => options.resolution = None,
                "resolution" => {
                    options.resolution = parse_size(value).or(options.resolution);
                }
                "map" => options.map = (!value.is_empty()).then(|| value.into()),
                "bots" => {
                    options.bots = value.parse().map_or(options.bots, |n: u8| n.min(MAX_BOTS));
                }
                "console" => read_flag(value, &mut options.console),
                "extra" => options.extra = value.into(),
                "keep_open" => read_flag(value, &mut options.keep_open),
                _ => {}
            }
        }
        options
    }

    fn to_text(&self) -> String {
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        format!(
            "folder={}\nfullscreen={}\nresolution={}\nmap={}\nbots={}\nconsole={}\nextra={}\nkeep_open={}\n",
            one_line(&self.folder),
            u8::from(self.fullscreen),
            self.resolution
                .map_or("desktop".into(), |(w, h)| format!("{w}x{h}")),
            self.map.as_deref().unwrap_or_default(),
            self.bots,
            u8::from(self.console),
            one_line(&self.extra),
            u8::from(self.keep_open),
        )
    }
}

fn read_flag(value: &str, flag: &mut bool) {
    match value {
        "0" => *flag = false,
        "1" => *flag = true,
        _ => {}
    }
}

fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.split_once('x')?;
    let side = |s: &str| s.parse().ok().filter(|v| (1..=16384).contains(v));
    Some((side(w)?, side(h)?))
}

/// Where the settings go: the working directory, as for the client's `config.cfg`, unless that lies
/// in a folder of the original, where nothing may be written, or cannot be written to. Then the
/// user's own folder for settings takes its place. The client is started in the same directory.
pub fn settings_dir(working_dir: &Path, user_dir: Option<PathBuf>) -> PathBuf {
    let in_game = working_dir
        .ancestors()
        .any(|dir| dir.join("valve").is_dir() || dir.join("cstrike").is_dir());
    let writable = || {
        File::options()
            .append(true)
            .create(true)
            .open(working_dir.join(SETTINGS_FILE))
            .is_ok()
    };
    if in_game || !writable() {
        user_dir.unwrap_or_else(std::env::temp_dir)
    } else {
        working_dir.to_path_buf()
    }
}

/// What the main screen can show.
#[derive(Debug, Clone, Default)]
pub struct Display {
    pub desktop: Option<(u32, u32)>,
    /// Full screen modes: width, height and refresh rate in thousandths of a hertz.
    pub modes: Vec<(u32, u32, u32)>,
}

impl Display {
    /// The sizes to choose from besides the desktop's own, small to large.
    pub fn sizes(&self, fullscreen: bool) -> Vec<(u32, u32)> {
        const WINDOWS: [(u32, u32); 13] = [
            (640, 480),
            (800, 600),
            (1024, 768),
            (1152, 864),
            (1280, 720),
            (1280, 800),
            (1280, 960),
            (1366, 768),
            (1440, 900),
            (1600, 900),
            (1600, 1200),
            (1920, 1080),
            (2560, 1440),
        ];
        let mut sizes: Vec<(u32, u32)> = if fullscreen {
            self.modes
                .iter()
                .filter(|&&(w, h, _)| (w >= 640 && h >= 480) && self.frequency((w, h)).is_some())
                .map(|&(w, h, _)| (w, h))
                .collect()
        } else {
            WINDOWS
                .into_iter()
                .filter(|&(w, h)| self.desktop.is_none_or(|(dw, dh)| w <= dw && h <= dh))
                .collect()
        };
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    }

    /// The highest refresh rate of a full screen mode, in hertz.
    fn frequency(&self, size: (u32, u32)) -> Option<u32> {
        self.modes
            .iter()
            .filter(|&&(w, h, _)| (w, h) == size)
            .map(|&(_, _, mhz)| (mhz + 500) / 1000)
            .filter(|&hz| hz > 0)
            .max()
    }
}

/// The client's arguments. The player's own ones stand last, so that they win.
pub fn client_args(root: &Path, options: &Options, display: &Display) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["--gamedir".into(), root.into()];
    // Both are always said, because the client's `config.cfg` may hold the other one.
    args.push(if options.fullscreen {
        "-fullscreen".into()
    } else {
        "-windowed".into()
    });
    // A size that is not in the list counts as the desktop's, as the window shows it.
    let chosen = options
        .resolution
        .filter(|size| display.sizes(options.fullscreen).contains(size));
    // The client takes a full screen mode of its own only together with a refresh rate; without one
    // it covers the desktop.
    let frequency = chosen
        .filter(|_| options.fullscreen)
        .and_then(|size| display.frequency(size));
    let size = chosen.or(display.desktop);
    if let Some((w, h)) = size {
        args.extend(["--resolution".into(), format!("{w}x{h}").into()]);
    }
    if let Some(hz) = frequency {
        args.extend(["-freq".into(), hz.to_string().into()]);
    }
    if options.console {
        args.push("--console".into());
    }
    if let Some(map) = &options.map {
        // The client runs `+` commands before it loads the map.
        args.extend(["+bot_quota".into(), options.bots.to_string().into()]);
        args.extend(["--map".into(), map.into()]);
    }
    args.extend(split_args(&options.extra).into_iter().map(OsString::from));
    args
}

/// Splits at blanks outside of double quotes. A backslash is a plain character, as in paths.
pub fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => args.extend(current.take()),
            c => current.get_or_insert_default().push(c),
        }
    }
    args.extend(current);
    args
}

/// The client next to the launcher.
pub fn client_path(launcher_dir: &Path) -> PathBuf {
    launcher_dir.join(format!("cs-client{}", std::env::consts::EXE_SUFFIX))
}

/// A client the launcher started.
pub struct RunningClient {
    child: Child,
    log: PathBuf,
}

impl RunningClient {
    pub fn start(client: &Path, args: &[OsString], dir: &Path) -> Result<Self, String> {
        let name = client.file_name().unwrap_or_default().to_string_lossy();
        if !client.is_file() {
            return Err(format!(
                "{name} is missing. It must lie next to the launcher, in\n{}",
                client.parent().unwrap_or(client).display()
            ));
        }
        let failed = |e: std::io::Error| format!("{name} could not be started: {e}");
        std::fs::create_dir_all(dir).map_err(failed)?;
        // A file and not a pipe: the client outlives the launcher.
        let log = dir.join(GAME_LOG_FILE);
        let output = || File::options().append(true).open(&log).map(Stdio::from);
        let (out, err) = File::create(&log)
            .and_then(|_| Ok((output()?, output()?)))
            .unwrap_or_else(|_| (Stdio::null(), Stdio::null()));
        let mut command = Command::new(client);
        command
            .args(args)
            .current_dir(dir)
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // The client is a console program and would open a console window of its own.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let child = command.spawn().map_err(failed)?;
        Ok(Self { child, log })
    }

    /// `None` while the client runs, then whether it ended well, or why it did not.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) if status.success() => Some(Ok(())),
            Ok(Some(status)) => Some(Err(failure_text(
                &read_tail(&self.log).unwrap_or_default(),
                &status.to_string(),
            ))),
            Err(e) => Some(Err(format!("The game cannot be watched: {e}"))),
        }
    }
}

fn read_tail(path: &Path) -> std::io::Result<String> {
    const TAIL: u64 = 64 * 1024;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The message of the last panic, or else the last line the client wrote, and how it ended.
fn failure_text(log: &str, status: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("note: "))
        .collect();
    let panic = lines
        .iter()
        .rposition(|line| line.contains("panicked at"))
        .and_then(|at| lines.get(at + 1));
    match panic.or(lines.last()) {
        Some(line) => {
            let short: String = line.chars().take(300).collect();
            format!("{short}\n({status})")
        }
        None => format!("It ended without a message ({status})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, deleted at its end.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("cs16_launcher_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, path: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }

        fn game(&self, name: &str) -> PathBuf {
            for file in [
                "hl.exe",
                "cstrike/maps/de_dust2.bsp",
                "cstrike/maps/cs_office.bsp",
                "valve/maps/c0a0.bsp",
            ] {
                self.file(&format!("{name}/{file}"));
            }
            self.0.join(name)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn error(input: &Path) -> String {
        check_folder(input.to_str().unwrap()).err().unwrap()
    }

    #[test]
    fn every_way_to_name_the_folder_leads_to_its_root() {
        let dir = TestDir::new("root");
        for name in ["Half-Life", "My Games (old)", "Контра 1.6", "ゲーム"] {
            let root = dir.game(name);
            let text = root.to_str().unwrap();
            for input in [
                text.to_string(),
                format!("  {text}  "),
                format!("\"{text}\""),
                format!("{text}/"),
                format!("{text}/cstrike"),
                format!("{text}/cstrike/"),
                format!("{text}/valve"),
                format!("{text}/hl.exe"),
            ] {
                let found = check_folder(&input).unwrap_or_else(|e| panic!("{input}: {e}"));
                assert_eq!(found.root, root, "{input}");
                assert_eq!(found.maps, ["cs_office", "de_dust2"], "{input}");
            }
        }
    }

    #[test]
    fn a_game_inside_a_folder_named_like_a_game_is_found() {
        let dir = TestDir::new("nested");
        let root = dir.game("cstrike 1.6");
        assert_eq!(check_folder(root.to_str().unwrap()).unwrap().root, root);
    }

    #[test]
    fn missing_parts_are_named() {
        let dir = TestDir::new("missing");
        assert!(check_folder(" ").err().unwrap().starts_with("Choose"));
        assert!(error(&dir.0.join("nowhere")).contains("does not exist"));
        assert!(error(&dir.0).contains("hl.exe"));
        dir.file("hl.exe");
        assert!(error(&dir.0).contains("not installed"));
        dir.file("cstrike/liblist.gam");
        assert!(error(&dir.0).contains("valve/ is missing"));
        dir.file("valve/maps/c0a0.bsp");
        assert!(error(&dir.0).contains("No maps"));
        std::fs::remove_dir_all(dir.0.join("cstrike")).unwrap();
        assert!(error(&dir.0).contains("No cstrike folder"));
    }

    #[test]
    fn half_life_maps_in_an_archive_are_left_out() {
        let dir = TestDir::new("pak");
        let root = dir.game("Half-Life");
        let mut pak = b"PACK".to_vec();
        pak.extend([12u32.to_le_bytes(), 128u32.to_le_bytes()].concat());
        for name in ["maps/c1a0.bsp", "maps/de_old.bsp"] {
            let mut entry = [0u8; 64];
            entry[..name.len()].copy_from_slice(name.as_bytes());
            pak.extend(entry);
        }
        std::fs::write(root.join("valve/pak0.pak"), pak).unwrap();
        let found = check_folder(root.to_str().unwrap()).unwrap();
        assert_eq!(found.maps, ["cs_office", "de_dust2", "de_old"]);
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = TestDir::new("settings");
        let options = Options {
            folder: "D:/Игры/Half Life = 1".into(),
            fullscreen: true,
            resolution: None,
            map: Some("de_dust2".into()),
            bots: 0,
            console: true,
            extra: "+name \"A = B\"".into(),
            keep_open: true,
        };
        options.save(&dir.0.join("new")).unwrap();
        assert_eq!(Options::load(&dir.0.join("new")), options);
        assert_eq!(
            Options::parse(&Options::default().to_text()),
            Options::default()
        );
    }

    #[test]
    fn a_broken_settings_file_keeps_the_defaults() {
        let dir = TestDir::new("broken");
        assert_eq!(Options::load(&dir.0), Options::default());
        std::fs::write(
            dir.0.join(SETTINGS_FILE),
            b"\xef\xbb\xbfbots=300\nresolution=0x7\nfullscreen=yes\n\xff\xfe\0=\nconsole\nold=1\nkeep_open=1\r\n",
        )
        .unwrap();
        let expected = Options {
            keep_open: true,
            ..Options::default()
        };
        assert_eq!(Options::load(&dir.0), expected);
        assert_eq!(Options::parse("bots=99").bots, MAX_BOTS);
    }

    #[test]
    fn nothing_is_kept_in_the_folder_of_the_original() {
        let dir = TestDir::new("keep");
        let root = dir.game("Half-Life");
        let user = dir.0.join("user");
        for inside in [root.clone(), root.join("cstrike/maps")] {
            assert_eq!(settings_dir(&inside, Some(user.clone())), user);
        }
        assert_eq!(settings_dir(&dir.0, Some(user.clone())), dir.0);
        let not_writable = dir.0.join("missing");
        assert_eq!(settings_dir(&not_writable, Some(user.clone())), user);
        check_folder(root.to_str().unwrap()).unwrap();
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
    }

    #[test]
    fn extra_arguments_are_split_at_blanks_outside_of_quotes() {
        for (text, args) in [
            ("", &[][..]),
            ("   ", &[]),
            ("-dev  +fps_max 100", &["-dev", "+fps_max", "100"]),
            ("+name \"Two Words\"", &["+name", "Two Words"]),
            (r#"--exec "exec my.cfg""#, &["--exec", "exec my.cfg"]),
            (r"-x C:\dir\ -y", &["-x", r"C:\dir\", "-y"]),
            ("a\"b c\"d \"\"", &["ab cd", ""]),
            ("\"open end", &["open end"]),
        ] {
            assert_eq!(split_args(text), args, "{text}");
        }
    }

    #[test]
    fn sizes_fit_the_screen() {
        let display = Display {
            desktop: Some((1920, 1080)),
            modes: vec![
                (1920, 1080, 59_940),
                (1024, 768, 60_000),
                (1024, 768, 143_981),
                (320, 200, 60_000),
                (800, 600, 0),
            ],
        };
        assert_eq!(display.sizes(true), [(1024, 768), (1920, 1080)]);
        assert_eq!(display.frequency((1024, 768)), Some(144));
        let windows = display.sizes(false);
        assert!(windows.contains(&(1280, 720)) && !windows.contains(&(2560, 1440)));
    }

    #[test]
    fn a_missing_client_is_named() {
        let dir = TestDir::new("client");
        let error = RunningClient::start(&client_path(&dir.0), &[], &dir.0)
            .err()
            .unwrap();
        assert!(error.contains("cs-client") && error.contains("missing"));
        assert!(error.contains(dir.0.to_str().unwrap()));
    }

    #[test]
    fn a_client_that_is_no_program_is_reported() {
        let dir = TestDir::new("no_program");
        dir.file("cs-client.exe");
        let error = RunningClient::start(&dir.0.join("cs-client.exe"), &[], &dir.0)
            .err()
            .unwrap();
        assert!(error.contains("could not be started"), "{error}");
    }

    /// This test program stands in for the client.
    fn run(dir: &TestDir, args: &[&str]) -> Result<(), String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let program = std::env::current_exe().unwrap();
        let mut client = RunningClient::start(&program, &args, &dir.0).unwrap();
        loop {
            if let Some(end) = client.poll() {
                return end;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn the_end_of_the_client_is_seen_with_its_reason() {
        let dir = TestDir::new("run");
        assert_eq!(run(&dir, &["--list"]), Ok(()));
        let error = run(&dir, &["--no-such-option"]).unwrap_err();
        assert!(error.contains("no-such-option"), "{error}");
    }

    #[test]
    fn the_reason_is_the_panic_message() {
        let log = "INFO start\nthread 'main' panicked at app.rs:1:\ncreate window: no display\nnote: run with\n";
        assert_eq!(
            failure_text(log, "exit code: 101"),
            "create window: no display\n(exit code: 101)"
        );
        assert!(failure_text("", "exit code: 1").contains("exit code: 1"));
    }
}
