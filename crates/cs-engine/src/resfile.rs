//! `maps/<map>.res`: the files a map needs besides itself (its wads, sky, models, sounds), so that
//! a player who joins is told of them and can fetch them.

use crate::game::GameDll;
use crate::server::Server;

/// The longest name the original keeps (`char[64]`).
const MAX_NAME: usize = 63;
/// The longest word its reader takes (`COM_Parse`).
const MAX_WORD: usize = 0x7ff;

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

/// The names in the text of a `.res` file, and a line for each one that is refused. An empty name
/// (`""`) ends the list, as in the original.
fn names(text: &[u8]) -> (Vec<String>, Vec<String>) {
    let mut text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    // The file is a C string to the original.
    text = text.split(|&c| c == 0).next().unwrap_or_default();
    let (mut good, mut refused) = (Vec::new(), Vec::new());
    while let Some((word, rest)) = next_word(text) {
        if word.is_empty() {
            break;
        }
        text = rest;
        match refusal(word) {
            Some(why) => refused.push(format!(
                "Can't precache {why} {}",
                String::from_utf8_lossy(word)
            )),
            None => {
                let word = &word[..word.len().min(MAX_NAME)];
                good.push(String::from_utf8_lossy(word).into_owned());
            }
        }
    }
    (good, refused)
}

impl<G: GameDll> Server<G> {
    /// hw.dll `0x10208cd0`, which `SV_ActivateServer` calls after the game has activated the map
    /// and before the tables are closed.
    pub(crate) fn precache_map_resources(&mut self) {
        let file = format!("maps/{}.res", self.map.name);
        let Some(text) = self.file_provider().and_then(|p| p.read_file(&file)) else {
            return;
        };
        let (good, refused) = names(&text);
        for line in refused {
            tracing::warn!(%file, "{line}");
        }
        for name in good {
            // The original stops the server at a full table; a map is no reason for that.
            if let Err(error) = self.precache.precache_generic(&name) {
                tracing::warn!(%file, %name, ?error, "file of the map not offered to players");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<String> {
        names(text.as_bytes()).0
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
            let (good, refused) = names(format!("{bad}\nlast.wav").as_bytes());
            assert_eq!(good, ["last.wav"], "{bad}");
            assert_eq!(refused.len(), 1, "{bad}");
        }
        assert_eq!(
            names(b"server.cfg").1,
            ["Can't precache .cfg files:  server.cfg"]
        );
    }

    #[test]
    fn an_empty_name_or_a_zero_byte_ends_the_list() {
        assert_eq!(read("a.wav \"\" b.wav"), ["a.wav"]);
        assert_eq!(names(b"a.wav\n\0b.wav").0, ["a.wav"]);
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
                let _ = names(&[a, b, a, b'/', b'/', b, a]);
                let _ = names(&[b, a, b'"', a, b]);
            }
        }
    }
}
