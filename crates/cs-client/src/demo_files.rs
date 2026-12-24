//! The engine's commands on demo files of the game folder: `listdemo` (hw.dll `0x10199540`),
//! `swapdemo` (`0x1019bfe0`), `setdemoinfo` (`0x1019b2a0`), `removedemo` (`0x1019acd0`) and
//! `appenddemo` (`0x10198080`). They
//! work on the bytes, so a demo comes out as it went in but for what was changed. The texts are
//! the original's, one console line each.

use cs_cvar::parser::atoi;
use std::path::{Path, PathBuf};

/// `demoheader_t`: magic, demo and net protocol, map, game folder, CRC, offset of the directory.
const HEADER_LEN: usize = 544;
/// `demoentry_t`: type, title, flags, CD track, time, frames, offset, length.
const ENTRY_LEN: usize = 92;
const DEMO_PROTOCOL: i32 = 5;
const NET_PROTOCOL: i32 = 48;

const TITLE: i32 = 0x1;
const PLAY: i32 = 0x4;
const FADE_IN_SLOW: i32 = 0x8;
const FADE_IN_FAST: i32 = 0x10;
const FADE_OUT_SLOW: i32 = 0x20;
const FADE_OUT_FAST: i32 = 0x40;

fn line(text: impl Into<String>) -> Vec<String> {
    vec![text.into()]
}

fn int(data: &[u8], at: usize) -> i32 {
    data.get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, i32::from_le_bytes)
}

fn put(data: &mut [u8], at: usize, value: i32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A C string in a field of the file.
fn text(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Whether a name typed at the console stays inside the game folder. The original only refuses
/// `..`; a drive or a leading slash would leave the folder here too.
pub fn is_local_name(name: &str) -> bool {
    !(name.contains("..") || name.contains(':') || name.starts_with(['/', '\\']))
}

/// The name with `.dem` when it has no extension (`COM_DefaultExtension`).
fn with_extension(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if file.contains('.') {
        name.to_string()
    } else {
        format!("{name}.dem")
    }
}

fn has_extension(name: &str, ext: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Whether the header and the directory are there. The error is what the console says.
fn entries(data: &[u8]) -> Result<std::ops::Range<usize>, Vec<String>> {
    let at = usize::try_from(int(data, 540)).unwrap_or(usize::MAX);
    let count = int(data, at.min(data.len()));
    let bogus = || {
        line(format!(
            "ERROR: demo had bogus # of directory entries:  {count}"
        ))
    };
    if !(1..=1024).contains(&count) {
        return Err(bogus());
    }
    let start = at.saturating_add(4);
    let end = start.saturating_add(count as usize * ENTRY_LEN);
    if end > data.len() {
        return Err(bogus());
    }
    Ok(start..end)
}

fn check_magic(data: &[u8], name: &str) -> Result<(), Vec<String>> {
    if data.len() < HEADER_LEN || &data[..6] != b"HLDEMO" {
        return Err(line(format!("{name} is not a demo file")));
    }
    Ok(())
}

/// The checks before a demo is changed.
fn check_editable(data: &[u8], name: &str) -> Result<std::ops::Range<usize>, Vec<String>> {
    check_magic(data, name)?;
    let (demo, net) = (int(data, 8), int(data, 12));
    if (demo, net) != (DEMO_PROTOCOL, NET_PROTOCOL) {
        return Err(vec![
            "ERROR: demo protocol outdated".to_string(),
            format!("Demo file protocols {net}N:{demo}D"),
            format!("Server protocol is at {NET_PROTOCOL}N:{DEMO_PROTOCOL}D"),
        ]);
    }
    entries(data)
}

/// What `listdemo` says about the bytes of a demo.
pub fn contents(data: &[u8], name: &str) -> Vec<String> {
    if let Err(out) = check_magic(data, name) {
        return out;
    }
    let mut out = vec![
        format!("Demo file protocols {}N:{}D", int(data, 12), int(data, 8)),
        format!("Server protocols at {NET_PROTOCOL}N:{DEMO_PROTOCOL}D"),
        format!("Map name :  {}", text(&data[16..276])),
        format!("Game .dll:  {}", text(&data[276..536])),
    ];
    let range = match entries(data) {
        Ok(range) => range,
        Err(error) => {
            out.extend(error);
            return out;
        }
    };
    out.push(String::new());
    for (i, e) in data[range].as_chunks::<ENTRY_LEN>().0.iter().enumerate() {
        let kind = if int(e, 0) == 0 {
            "Start segment"
        } else {
            "Normal segment"
        };
        let title = text(&e[4..68]);
        let time = f32::from_bits(int(e, 76) as u32);
        out.push(format!("{}:  {kind}", i + 1));
        out.push(format!("  \"{title:>20}\""));
        out.push(format!("Time:  {time:.2} s."));
        out.push(format!("Frames:  {}", int(e, 80)));
        out.push(format!(
            "Size:  {:.2}K",
            f64::from(int(e, 88) as f32) / 1024.0
        ));
        let flags = int(e, 68);
        if flags != 0 {
            out.push("  Flags:".to_string());
        }
        if flags & TITLE != 0 {
            out.push(format!("     Title \"{title}\""));
        }
        if flags & PLAY != 0 {
            out.push(format!("     Play {}", int(e, 72)));
        }
        for (bit, fade) in [
            (FADE_IN_SLOW, "in slow"),
            (FADE_IN_FAST, "in fast"),
            (FADE_OUT_SLOW, "out slow"),
            (FADE_OUT_FAST, "out fast"),
        ] {
            if flags & bit != 0 {
                out.push(format!("     Fade {fade}"));
            }
        }
        out.push(String::new());
    }
    out
}

/// `swapdemo`: the segments `first` and `second`, counted from 1.
fn swap(data: &mut [u8], name: &str, first: i32, second: i32) -> Result<(), Vec<String>> {
    let range = check_editable(data, name)?;
    let dir = &mut data[range];
    let count = dir.len() / ENTRY_LEN;
    let index = |seg: i32| {
        usize::try_from(seg.wrapping_sub(1))
            .ok()
            .filter(|i| *i < count)
    };
    // The original reads before the list for a second segment below 1.
    let (Some(a), Some(b)) = (index(first), index(second)) else {
        return Err(line(format!("ERROR: demo only has {count} entries")));
    };
    for k in 0..ENTRY_LEN {
        dir.swap(a * ENTRY_LEN + k, b * ENTRY_LEN + k);
    }
    Ok(())
}

/// `removedemo`: the demo without segment `segment` (counted from 1) and its frames.
fn remove(data: &[u8], name: &str, segment: i32) -> Result<Vec<u8>, Vec<String>> {
    let range = check_editable(data, name)?;
    let (kept, _) = data[range].as_chunks::<ENTRY_LEN>();
    let count = kept.len();
    if count == 1 {
        return Err(line("ERROR: Can't remove last directory entry."));
    }
    let gone = (segment as usize).saturating_sub(1);
    // The original writes past its list here.
    if gone >= count {
        return Err(line(format!("ERROR: demo only has {count} entries")));
    }
    let mut out = data[..HEADER_LEN].to_vec();
    let mut directory = (count as i32 - 1).to_le_bytes().to_vec();
    for (i, entry) in kept.iter().enumerate() {
        if i == gone {
            continue;
        }
        let at = usize::try_from(int(entry, 84)).unwrap_or(usize::MAX);
        let len = usize::try_from(int(entry, 88)).unwrap_or(usize::MAX);
        let Some(frames) = data.get(at..at.saturating_add(len)) else {
            return Err(line(format!("{name} is not a demo file")));
        };
        let mut entry = *entry;
        put(&mut entry, 84, out.len() as i32);
        out.extend_from_slice(frames);
        directory.extend_from_slice(&entry);
    }
    let at = out.len() as i32;
    put(&mut out, 540, at);
    out.extend(directory);
    Ok(out)
}

/// The flags of `setdemoinfo` on one directory entry, and what is said about the wrong ones.
fn set_info(entry: &mut [u8], words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = words.iter().map(String::as_str);
    let mut next = || words.next().filter(|w| !w.is_empty());
    let is = |word: Option<&str>, what: &str| word.is_some_and(|w| w.eq_ignore_ascii_case(what));
    while let Some(flag) = next() {
        let flags = int(entry, 68);
        let flag_is = |what: &str| flag.eq_ignore_ascii_case(what);
        if flag_is("-TITLE") {
            put(entry, 68, flags & !TITLE);
        } else if flag_is("-PLAY") {
            put(entry, 68, flags & !PLAY);
        } else if flag_is("-FADE") {
            let fades = FADE_IN_SLOW | FADE_IN_FAST | FADE_OUT_SLOW | FADE_OUT_FAST;
            put(entry, 68, flags & !fades);
        } else if flag_is("TITLE") {
            match next() {
                Some(title) => {
                    let bytes = &title.as_bytes()[..title.len().min(63)];
                    entry[4..68].fill(0);
                    entry[4..4 + bytes.len()].copy_from_slice(bytes);
                    put(entry, 68, flags | TITLE);
                }
                None => out.push("Title flag requires a double-quoted value.".to_string()),
            }
        } else if flag_is("PLAY") {
            match next() {
                Some(track) => {
                    put(entry, 72, atoi(track));
                    put(entry, 68, flags | PLAY);
                }
                None => out.push("Play flag requires a cd track #.".to_string()),
            }
        } else if flag_is("FADE") {
            let direction = next();
            if direction.is_none() {
                out.push("Fade flag requires a direction and speed (in fast, e.g.)".to_string());
                continue;
            }
            let (fast, slow) = if is(direction, "IN") {
                (FADE_IN_FAST, FADE_IN_SLOW)
            } else if is(direction, "OUT") {
                (FADE_OUT_FAST, FADE_OUT_SLOW)
            } else {
                out.push("Fade flag requires a direction (in or out).".to_string());
                continue;
            };
            let speed = next();
            if is(speed, "FAST") {
                put(entry, 68, flags | fast);
            } else if is(speed, "SLOW") {
                put(entry, 68, flags | slow);
            } else {
                out.push("Fade flag requires a speed (fast or slow).".to_string());
            }
        } else {
            out.push(format!("Setdemoinfo, unrecognized flag:  {flag}"));
            break;
        }
    }
    out
}

/// Writes the demo next to the old one and puts it in its place, as the original does with its
/// `.dm2`.
pub fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let temp = path.with_extension("dm2");
    std::fs::write(&temp, data)?;
    std::fs::rename(&temp, path)
}

/// `listdemo`, `swapdemo`, `setdemoinfo` or `removedemo` as typed (`args` without the command's name) on a file
/// of `dir`. `busy`: a demo is recorded or played.
pub fn run(dir: &Path, command: &str, args: &[String], busy: bool) -> Vec<String> {
    if busy {
        return line(match command {
            "listdemo" => "Listdemo only available when not running or recording.",
            "swapdemo" => "Swapdemo only available when not running or recording a demo.",
            "removedemo" => "Removedemo only available when not running or recording a demo.",
            _ => "Setdemoinfo only available when not running or recording a demo.",
        });
    }
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match command {
        "swapdemo" if args.len() != 3 => {
            return vec![
                "Swapdemo <demoname> <seg#> <seg#>".to_string(),
                "Swaps segments, segment 1 cannot be moved".to_string(),
            ];
        }
        "removedemo" if args.len() != 2 => {
            return vec![
                "removedemo <demoname> <segment to remove>".to_string(),
                "Segment 1 cannot be removed".to_string(),
            ];
        }
        "setdemoinfo" if args.len() < 2 => {
            return [
                "Setdemoinfo <demoname> <seg#> <info ...>",
                "   title \"text\"",
                "   play tracknum",
                "   fade <in | out> <fast | slow>",
                "",
                "Use -option to disable, e.g., -title",
            ]
            .map(String::from)
            .to_vec();
        }
        _ => {}
    }
    // `listdemo` alone looks anywhere (hw.dll 0x10199540).
    if command != "listdemo" && !is_local_name(arg(0)) {
        return line("Relative pathnames are not allowed.");
    }
    let segment = atoi(arg(1));
    if command != "listdemo" && segment <= 1 {
        return line(match command {
            "swapdemo" => "Cannot swap the STARTUP segment.",
            "removedemo" => "Cannot remove the STARTUP segment.",
            _ => "Cannot Setdemoinfo the STARTUP segment.",
        });
    }
    let name = with_extension(arg(0));
    let path: PathBuf = dir.join(&name);
    if command == "listdemo" {
        let mut out = line(format!("Demo contents for {name}."));
        match std::fs::read(&path) {
            Ok(data) => out.extend(contents(&data, &name)),
            Err(_) => out.push("ERROR: couldn't open.".to_string()),
        }
        return out;
    }
    let swapping = command == "swapdemo";
    if !has_extension(&name, "dem") {
        let what = if swapping { "" } else { "file " };
        return line(format!(
            "Error: couldn't open {what}{name}, demo files must have .dem extension."
        ));
    }
    if command == "removedemo" {
        let mut out = line(format!("Removing segment {segment} from demo {name}."));
        let Ok(data) = std::fs::read(&path) else {
            out.push(format!(
                "Error: couldn't open demo file {name} for segment removal."
            ));
            return out;
        };
        match remove(&data, &name, segment) {
            Err(error) => out.extend(error),
            Ok(new) => {
                out.push("Replacing old demo with edited version.".to_string());
                if let Err(e) = replace(&path, &new) {
                    out.push(format!("Error: couldn't open {name}. ({e})"));
                }
            }
        }
        return out;
    }
    let mut out = line(if swapping {
        format!(
            "Swapping segment {segment} for {} from demo {name}.",
            atoi(arg(2))
        )
    } else {
        format!("Setting info for segment {segment} in demo {name}.")
    });
    let Ok(mut data) = std::fs::read(&path) else {
        let what = if swapping { "swapping" } else { "Setdemoinfo" };
        out.push(format!("Error: couldn't open demo file {name} for {what}."));
        return out;
    };
    if swapping {
        if let Err(error) = swap(&mut data, &name, segment, atoi(arg(2))) {
            out.extend(error);
            return out;
        }
    } else {
        let range = match check_editable(&data, &name) {
            Ok(range) => range,
            Err(error) => {
                out.extend(error);
                return out;
            }
        };
        // A segment past the list changes nothing in the file.
        let at = (segment as usize - 1).saturating_mul(ENTRY_LEN);
        let mut entry = data[range.clone()]
            .get(at..at.saturating_add(ENTRY_LEN))
            .map_or_else(|| vec![0; ENTRY_LEN], <[u8]>::to_vec);
        out.extend(set_info(&mut entry, &args[2..]));
        if let Some(there) = data[range].get_mut(at..at.saturating_add(ENTRY_LEN)) {
            there.copy_from_slice(&entry);
        }
    }
    out.push("Replacing old demo with edited version.".to_string());
    if let Err(e) = replace(&path, &data) {
        out.push(format!("Error: couldn't open {name}. ({e})"));
    }
    out
}

/// The demo `appenddemo` adds to: its path and bytes, when it can be added to on `map`.
pub fn open_to_append(
    dir: &Path,
    name: &str,
    map: &str,
) -> (Vec<String>, Option<(PathBuf, Vec<u8>)>) {
    let name = with_extension(name);
    if !has_extension(&name, "dem") {
        let error = format!("Error: couldn't open {name}, demo files must have .dem extension.");
        return (line(error), None);
    }
    let mut out = line(format!("Appending to demo {name}."));
    let path = dir.join(&name);
    let Ok(data) = std::fs::read(&path) else {
        out.push(format!(
            "Error:  couldn't open demo file {name} for appending."
        ));
        return (out, None);
    };
    let checked = check_magic(&data, &name).and_then(|()| {
        if !text(&data[16..276]).eq_ignore_ascii_case(map) {
            return Err(line(format!(
                "{name} was recorded on a different map, cannot append."
            )));
        }
        check_editable(&data, &name)
    });
    match checked {
        Ok(_) => (out, Some((path, data))),
        Err(error) => {
            out.extend(error);
            (out, None)
        }
    }
}

/// `old` with the last segment of `new`, a recording made just now, as one segment more.
pub fn append(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let old_dir = entries(old).ok()?;
    let new_dir = entries(new).ok()?;
    let mut entry = new[new_dir].as_chunks::<ENTRY_LEN>().0.last()?.to_vec();
    let from = usize::try_from(int(&entry, 84)).ok()?;
    let length = usize::try_from(int(&entry, 88)).ok()?;
    let frames = new.get(from..from.checked_add(length)?)?;
    let count = old_dir.len() / ENTRY_LEN;
    if count >= 1024 {
        return None;
    }
    // The new frames go where the old directory began, and the directory follows them.
    let at = old_dir.start - 4;
    let mut out = old.get(..at)?.to_vec();
    out.extend_from_slice(frames);
    let directory = i32::try_from(out.len()).ok()?;
    out.extend_from_slice(&(count as i32 + 1).to_le_bytes());
    out.extend_from_slice(&old[old_dir]);
    put(&mut entry, 0, 1);
    entry[4..68].fill(0);
    let title = format!("Playback '{count}'");
    entry[4..4 + title.len()].copy_from_slice(title.as_bytes());
    put(&mut entry, 68, 0);
    put(&mut entry, 84, i32::try_from(at).ok()?);
    out.extend_from_slice(&entry);
    put(&mut out, 540, directory);
    Some(out)
}

/// The seconds and frames of the game a recording took: its last frame says them.
pub fn recorded(data: &[u8]) -> Option<(f32, i32)> {
    let range = entries(data).ok()?;
    let entry = data[range].as_chunks::<ENTRY_LEN>().0.last()?;
    let end = usize::try_from(int(entry, 84))
        .ok()?
        .checked_add(usize::try_from(int(entry, 88)).ok()?)?;
    // `dem_stop`: type, time, frame.
    let at = end.checked_sub(8).filter(|_| end <= data.len())?;
    Some((f32::from_bits(int(data, at) as u32), int(data, at + 4)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A demo of two segments: the start and one of play, with `frames` as their bytes.
    fn demo(map: &str, frames: [&[u8]; 2]) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_LEN];
        out[..6].copy_from_slice(b"HLDEMO");
        put(&mut out, 8, DEMO_PROTOCOL);
        put(&mut out, 12, NET_PROTOCOL);
        out[16..16 + map.len()].copy_from_slice(map.as_bytes());
        out[276..283].copy_from_slice(b"cstrike");
        let mut dir = 2i32.to_le_bytes().to_vec();
        for (i, (title, bytes)) in ["LOADING", "Playback"].iter().zip(frames).enumerate() {
            let mut e = vec![0u8; ENTRY_LEN];
            put(&mut e, 0, i as i32);
            e[4..4 + title.len()].copy_from_slice(title.as_bytes());
            put(&mut e, 72, -1);
            put(&mut e, 76, 1.5f32.to_bits() as i32);
            put(&mut e, 80, 7);
            put(&mut e, 84, out.len() as i32);
            put(&mut e, 88, bytes.len() as i32);
            out.extend_from_slice(bytes);
            dir.extend(e);
        }
        let at = out.len() as i32;
        put(&mut out, 540, at);
        out.extend(dir);
        out
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("cs16-demo-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn removedemo_drops_a_segment_and_its_frames() {
        let dir = Folder::new("remove");
        std::fs::write(dir.0.join("a.dem"), demo("de_dust2", [b"abc", b"defg"])).unwrap();
        assert_eq!(
            run(&dir.0, "removedemo", &words("a"), false),
            [
                "removedemo <demoname> <segment to remove>",
                "Segment 1 cannot be removed"
            ]
        );
        assert_eq!(
            run(&dir.0, "removedemo", &words("a 1"), false),
            ["Cannot remove the STARTUP segment."]
        );
        assert_eq!(
            run(&dir.0, "removedemo", &words("a 2"), true),
            ["Removedemo only available when not running or recording a demo."]
        );
        assert_eq!(
            run(&dir.0, "removedemo", &words("a 2"), false),
            [
                "Removing segment 2 from demo a.dem.",
                "Replacing old demo with edited version."
            ]
        );
        let data = std::fs::read(dir.0.join("a.dem")).unwrap();
        assert_eq!(data.len(), HEADER_LEN + 3 + 4 + ENTRY_LEN);
        assert_eq!(&data[HEADER_LEN..HEADER_LEN + 3], b"abc");
        let entry = entries(&data).unwrap();
        assert_eq!(int(&data[entry.clone()], 84) as usize, HEADER_LEN);
        assert_eq!(
            run(&dir.0, "removedemo", &words("a 2"), false)[1],
            "ERROR: Can't remove last directory entry."
        );
    }

    #[test]
    fn listdemo_prints_the_header_and_the_segments() {
        let dir = Folder::new("list");
        std::fs::write(dir.0.join("a.dem"), demo("de_dust2", [&[0; 512], b"x"])).unwrap();
        let out = run(&dir.0, "listdemo", &words("a"), false);
        assert_eq!(
            out[..8],
            [
                "Demo contents for a.dem.",
                "Demo file protocols 48N:5D",
                "Server protocols at 48N:5D",
                "Map name :  de_dust2",
                "Game .dll:  cstrike",
                "",
                "1:  Start segment",
                "  \"             LOADING\"",
            ]
        );
        assert_eq!(
            out[8..12],
            ["Time:  1.50 s.", "Frames:  7", "Size:  0.50K", ""]
        );
        assert_eq!(out[12], "2:  Normal segment");
        assert_eq!(
            run(&dir.0, "listdemo", &words("none"), false),
            ["Demo contents for none.dem.", "ERROR: couldn't open."]
        );
        assert_eq!(
            run(&dir.0, "listdemo", &words("a"), true),
            ["Listdemo only available when not running or recording."]
        );
    }

    #[test]
    fn setdemoinfo_sets_and_clears_the_flags_of_a_segment() {
        let dir = Folder::new("info");
        let path = dir.0.join("a.dem");
        std::fs::write(&path, demo("de_dust2", [b"a", b"b"])).unwrap();
        let mut args = words("a 2 title x play 5 fade in fast fade out slow");
        args[3] = "The end".into();
        let out = run(&dir.0, "setdemoinfo", &args, false);
        assert_eq!(
            out,
            [
                "Setting info for segment 2 in demo a.dem.",
                "Replacing old demo with edited version."
            ]
        );
        let listed = run(&dir.0, "listdemo", &words("a"), false);
        let flags = listed.iter().position(|l| l == "  Flags:").unwrap();
        assert_eq!(
            listed[flags + 1..flags + 5],
            [
                "     Title \"The end\"",
                "     Play 5",
                "     Fade in fast",
                "     Fade out slow"
            ]
        );
        let out = run(
            &dir.0,
            "setdemoinfo",
            &words("a 2 -title -play -fade bad"),
            false,
        );
        assert_eq!(out[1], "Setdemoinfo, unrecognized flag:  bad");
        let listed = run(&dir.0, "listdemo", &words("a"), false);
        assert!(!listed.contains(&"  Flags:".to_string()), "{listed:?}");
        let out = run(
            &dir.0,
            "setdemoinfo",
            &words("a 2 fade sideways play"),
            false,
        );
        assert_eq!(
            out[1..3],
            [
                "Fade flag requires a direction (in or out).",
                "Play flag requires a cd track #."
            ]
        );
        assert_eq!(
            run(&dir.0, "setdemoinfo", &words("a 1 -fade"), false),
            ["Cannot Setdemoinfo the STARTUP segment."]
        );
        assert!(!dir.0.join("a.dm2").exists());
    }

    #[test]
    fn swapdemo_swaps_the_directory_entries() {
        let dir = Folder::new("swap");
        let path = dir.0.join("a.dem");
        let two = demo("de_dust2", [b"a", b"b"]);
        // A third segment to swap the second with.
        let three = append(&two, &demo("de_dust2", [b"c", b"d"])).unwrap();
        std::fs::write(&path, &three).unwrap();
        let out = run(&dir.0, "swapdemo", &words("a 2 3"), false);
        assert_eq!(out[0], "Swapping segment 2 for 3 from demo a.dem.");
        assert_eq!(out[1], "Replacing old demo with edited version.");
        let swapped = std::fs::read(&path).unwrap();
        let dir_of = |data: &[u8]| data[entries(data).unwrap()].to_vec();
        let (before, after) = (dir_of(&three), dir_of(&swapped));
        assert_eq!(after[ENTRY_LEN..2 * ENTRY_LEN], before[2 * ENTRY_LEN..]);
        assert_eq!(after[2 * ENTRY_LEN..], before[ENTRY_LEN..2 * ENTRY_LEN]);
        for wrong in ["a 2 4", "a 2 0"] {
            let out = run(&dir.0, "swapdemo", &words(wrong), false);
            assert_eq!(out[1], "ERROR: demo only has 3 entries", "{wrong}");
        }
    }

    #[test]
    fn appended_frames_are_one_segment_more() {
        let old = demo("de_dust2", [b"first", b"second"]);
        let new = demo("de_dust2", [b"signon", b"third"]);
        let out = append(&old, &new).unwrap();
        let range = entries(&out).unwrap();
        let dir = &out[range];
        assert_eq!(dir.len(), 3 * ENTRY_LEN);
        let last = &dir[2 * ENTRY_LEN..];
        assert_eq!(text(&last[4..68]), "Playback '2'");
        let from = int(last, 84) as usize;
        assert_eq!(&out[from..from + int(last, 88) as usize], b"third");
        assert_eq!(&out[HEADER_LEN..from], b"firstsecond");

        let folder = Folder::new("append");
        std::fs::write(folder.0.join("a.dem"), &old).unwrap();
        let (said, open) = open_to_append(&folder.0, "a", "de_aztec");
        assert_eq!(
            said[1],
            "a.dem was recorded on a different map, cannot append."
        );
        assert!(open.is_none());
        // The last nine bytes of a segment are its stop frame.
        let mut stop = vec![5u8];
        stop.extend(2.5f32.to_le_bytes());
        stop.extend(250i32.to_le_bytes());
        assert_eq!(recorded(&demo("de_dust2", [b"a", &stop])), Some((2.5, 250)));
        let (said, open) = open_to_append(&folder.0, "a", "de_dust2");
        assert_eq!(said, ["Appending to demo a.dem."]);
        assert_eq!(open.unwrap().1, old);
    }

    #[test]
    fn what_a_recording_took_is_read_from_what_the_recorder_writes() {
        use cs_clientcore::demo::DemoRecorder;
        let mut rec = DemoRecorder::new("de_dust2", "cstrike", 1, 48);
        rec.record_svc_packet(1.0, true, &[1], Default::default(), [1; 7]);
        rec.mark_signon_complete(1.05);
        rec.record_svc_packet(3.5, false, &[1], Default::default(), [2; 7]);
        let bytes = rec.finish().unwrap();
        let parsed = cs_proto48::demo::parse_demo(&bytes).unwrap();
        let play = parsed.directory.last().unwrap();
        let last = play.frames.last().unwrap();
        assert!(play.track_time > 0.0 && last.frame > 0);
        assert_eq!(recorded(&bytes), Some((play.track_time, last.frame)));
    }

    #[test]
    fn a_name_cannot_leave_the_game_folder() {
        for name in ["../a", "a/../../b", "c:/a", "C:a", "/a", "\\a"] {
            assert!(!is_local_name(name), "{name}");
            let dir = Folder::new("escape");
            for command in ["swapdemo", "setdemoinfo"] {
                let args = [name.to_string(), "2".to_string(), "3".to_string()];
                assert_eq!(
                    run(&dir.0, command, &args, false),
                    ["Relative pathnames are not allowed."],
                    "{command} {name}"
                );
            }
        }
        assert!(is_local_name("demos/first.dem"));
    }
}
