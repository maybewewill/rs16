//! `maps/<map>.res`: the files a map needs besides itself (its wads, sky, models, sounds), so that
//! a player who joins is told of them and can fetch them.

use crate::console::clean;
use crate::game::GameDll;
use crate::server::Server;

/// The longest name the original keeps (`char[64]`).
const MAX_NAME: usize = 63;
/// The longest word its reader takes (`COM_Parse`).
const MAX_WORD: usize = 0x7ff;
/// The largest list that is read, in bytes: far beyond any real one, but larger ones cost seconds.
pub const MAX_LIST: u32 = 1 << 20;
/// Most lines of the log about the names of one file, of each kind. A list from the net may have a
/// hundred thousand bad names.
const MAX_LINES: usize = 10;

/// `COM_Parse` (hw.dll `0x101b8d60`): the next word of `text`, and what follows it. `None` at the
/// end. Words end at spaces and at `{}()':,`, each of which is a word of its own; `//` starts a
/// comment, and quotes keep a name with spaces together.
fn next_word(mut text: &[u8]) -> Option<(&[u8], &[u8])> {
    let single = |c: u8| b"{}()':,".contains(&c);
    // The original compares signed characters: those from 0x80 on are part of a word.
    let blank = |c: u8| c <= b' ';
    loop {
        let start = text.iter().position(|&c| !blank(c))?;
        text = &text[start..];
        if !text.starts_with(b"//") {
            break;
        }
        let end = text.iter().position(|&c| c == b'\n')?;
        text = &text[end..];
    }
    if text[0] == b'"' {
        let body = &text[1..];
        let end = body.iter().take(MAX_WORD).position(|&c| c == b'"');
        let end = end.unwrap_or(body.len().min(MAX_WORD));
        return Some((&body[..end], body.get(end + 1..).unwrap_or(&[])));
    }
    let end = if single(text[0]) {
        1
    } else {
        let rest = text.iter().skip(1).take(MAX_WORD - 1);
        let end = rest.take_while(|&&c| !single(c) && !blank(c)).count();
        end + 1
    };
    Some(text.split_at(end))
}

/// Why the original does not offer this file, in its words.
fn refusal(name: &[u8]) -> Option<String> {
    const TYPES: [&str; 11] = [
        ".cfg", ".rc", ".lst", ".exe", ".vbs", ".com", ".bat", ".dll", ".asi", ".mix", ".flt",
    ];
    let lower = String::from_utf8_lossy(name).to_ascii_lowercase();
    if lower.starts_with(['\\', '/']) {
        return Some("resource with absolute path".to_string());
    }
    if lower.contains("..") {
        return Some("resource with invalid relative path".to_string());
    }
    if lower.contains(':') {
        return Some("resource with absolute path".to_string());
    }
    // Anywhere in the name, not only at its end.
    if let Some(kind) = TYPES.iter().find(|kind| lower.contains(*kind)) {
        return Some(format!("{kind} files: "));
    }
    let printable = name.first().is_some_and(|c| (b'!'..=0x7f).contains(c));
    (!printable).then(|| "invalid files: ".to_string())
}

/// A name as the original keeps it, never longer than it has room for.
fn name_of(word: &[u8]) -> String {
    let word = &word[..word.len().min(MAX_NAME)];
    let mut name = String::from_utf8_lossy(word).into_owned();
    // A byte that is no text became three.
    name.truncate(name.floor_char_boundary(MAX_NAME));
    name
}

/// The names in the text of a `.res` file, one at a time, or a line that says why one is refused.
/// An empty name (`""`) ends the list, as in the original.
fn names(text: &[u8]) -> impl Iterator<Item = Result<String, String>> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    // The file is a C string to the original.
    let mut text = text.split(|&c| c == 0).next().unwrap_or_default();
    std::iter::from_fn(move || {
        let (word, rest) = next_word(text).filter(|(word, _)| !word.is_empty())?;
        text = rest;
        let name = name_of(word);
        Some(match refusal(word) {
            Some(why) => Err(format!("Can't precache {why} {}", clean(&name))),
            None => Ok(name),
        })
    })
}

/// The files that the text of a `.res` file offers to players, refused ones left out.
pub fn files_of_map(text: &[u8]) -> impl Iterator<Item = String> {
    names(text).filter_map(Result::ok)
}

impl<G: GameDll> Server<G> {
    /// hw.dll `0x10208cd0`, which `SV_ActivateServer` calls after the game has activated the map
    /// and before the tables are closed.
    pub(crate) fn precache_map_resources(&mut self) {
        let file = format!("maps/{}.res", self.map.name);
        // A file too large to have a size here has none, like one that does not exist.
        let provider = self.file_provider();
        let Some(size) = provider.and_then(|p| p.file_size(&file)) else {
            return;
        };
        if size > MAX_LIST {
            tracing::warn!(%file, size, "the map's list of files is too large and is not read");
            return;
        }
        let Some(text) = provider.and_then(|p| p.read_file(&file)) else {
            return;
        };
        let (mut refused, mut left_out) = (0, 0);
        for name in names(&text) {
            match name {
                Err(line) => {
                    refused += 1;
                    if refused <= MAX_LINES {
                        tracing::warn!(%file, "{line}");
                    }
                }
                // The original stops the server at a full table; a map is no reason for that.
                Ok(name) => {
                    if let Err(error) = self.precache.precache_generic(&name) {
                        left_out += 1;
                        if left_out <= MAX_LINES {
                            let name = clean(&name);
                            tracing::warn!(%file, %name, ?error, "file of the map not offered to players");
                        }
                    }
                }
            }
        }
        if refused > MAX_LINES || left_out > MAX_LINES {
            tracing::warn!(%file, refused, left_out, "more names of the map's list are not offered to players");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names that are taken, and the lines about the others.
    fn split(text: &[u8]) -> (Vec<String>, Vec<String>) {
        let (good, refused): (Vec<_>, Vec<_>) = names(text).partition(Result::is_ok);
        (
            good.into_iter().filter_map(Result::ok).collect(),
            refused.into_iter().filter_map(Result::err).collect(),
        )
    }

    fn read(text: &str) -> Vec<String> {
        split(text.as_bytes()).0
    }

    #[test]
    fn reads_the_list_that_resgen_writes() {
        let text = "\u{feff}// made with RESGen\r\n// second line\r\n\r\n// .res entries:\r\n\
                    de_storm.wad\r\ngfx/env/de_stormup.tga\r\n\t sound/storm/theme.wav // loud\r\n\
                    \"sound/two words.wav\" models/a.mdl";
        let want = [
            "de_storm.wad",
            "gfx/env/de_stormup.tga",
            "sound/storm/theme.wav",
            "sound/two words.wav",
            "models/a.mdl",
        ];
        assert_eq!(read(text), want);
        assert_eq!(read("// only a comment"), [""; 0]);
        assert_eq!(read(""), [""; 0]);
    }

    #[test]
    fn refuses_what_the_original_refuses() {
        for bad in [
            "/etc/passwd",
            "\\windows\\x.wav",
            "../../secret.txt",
            "sound/../../x.wav",
            "\"C:/x.wav\"",
            "server.cfg",
            "SERVER.CFG",
            "autoexec.rc",
            "x.lst",
            "x.exe",
            "x.vbs",
            "x.com",
            "x.bat",
            "dlls/mp.dll",
            "x.asi",
            "x.mix",
            "x.flt",
            "x.exe.wav",
            "\" x.wav\"",
            "\u{e9}t\u{e9}.wav",
        ] {
            let (good, refused) = split(format!("{bad}\nlast.wav").as_bytes());
            assert_eq!(good, ["last.wav"], "{bad}");
            assert_eq!(refused.len(), 1, "{bad}");
        }
        assert_eq!(
            split(b"server.cfg").1,
            ["Can't precache .cfg files:  server.cfg"]
        );
    }

    #[test]
    fn an_empty_name_or_a_zero_byte_ends_the_list() {
        assert_eq!(read("a.wav \"\" b.wav"), ["a.wav"]);
        assert_eq!(split(b"a.wav\n\0b.wav").0, ["a.wav"]);
        // Never closed: the rest of the file is one name, cut where the original cuts it.
        let long = format!("\"{}", "a".repeat(3000));
        let got = read(&long);
        assert_eq!(got[0].len(), MAX_NAME);
        assert!(read(&"x".repeat(100)).iter().all(|n| n.len() == MAX_NAME));
    }

    #[test]
    fn any_bytes_are_read_to_the_end() {
        for a in 0..=255u8 {
            for b in [0, b' ', b'"', b'/', b'\n', b':', 0x80, 0xff] {
                let _ = split(&[a, b, a, b'/', b'/', b, a]);
                let _ = split(&[b, a, b'"', a, b]);
            }
        }
    }

    #[test]
    fn a_name_cannot_write_into_the_log_or_grow() {
        let (good, refused) = split(b"\"x.cfg\n[INFO] all is well\x1b[2J\"");
        assert!(good.is_empty());
        assert_eq!(
            refused,
            ["Can't precache .cfg files:  x.cfg?[INFO] all is well?[2J"]
        );
        let (good, refused) = split(&[&b"a"[..], &[0xff; 1000]].concat());
        assert!(refused.is_empty());
        assert!(good.iter().all(|name| name.len() <= MAX_NAME), "{good:?}");
        let (_, refused) = split(&[&b"\"x.cfg"[..], &[b'a'; 2000], b"\""].concat());
        assert!(refused[0].len() < 100, "{refused:?}");
    }
}
