//! The client's commands `autobuy` and `rebuy` (client.dll `0x10052dd0`, `0x10053840`).
//!
//! The server does not know them. The first use after the server's `InitHUD` sends the list of
//! `autobuy.txt` or `rebuy.txt`, from which the server buys at once; every later one is the short
//! `cl_autobuy` or `cl_rebuy`.

use crate::hud::HudState;
use crate::resources::ResourceFiles;

/// The command is built in 256 bytes with its end.
const MAX_COMMAND_LEN: usize = 255;

/// What becomes of a console line on its way to the server.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QuickBuy {
    /// It is none of the two commands.
    Other,
    /// This goes to the server in its place.
    Send(String),
    /// The list's file is missing: nothing goes out, and the next use is the short command.
    NoList,
}

/// The commands as the original's: any case, arguments ignored.
pub(crate) fn command(line: &str, hud: &mut HudState, files: &dyn ResourceFiles) -> QuickBuy {
    let name = line.split_ascii_whitespace().next().unwrap_or("");
    let (sent, file, first, later, skip) = if name.eq_ignore_ascii_case("autobuy") {
        let sent = &mut hud.autobuy_list_sent;
        (sent, "autobuy.txt", "cl_setautobuy", "cl_autobuy \n", None)
    } else if name.eq_ignore_ascii_case("rebuy") {
        // `ExtraCash` stands in old files and means nothing to a server.
        let sent = &mut hud.rebuy_list_sent;
        let skip = Some("ExtraCash");
        (sent, "rebuy.txt", "cl_setrebuy", "cl_rebuy \n", skip)
    } else {
        return QuickBuy::Other;
    };
    if std::mem::replace(sent, true) {
        return QuickBuy::Send(later.to_string());
    }
    let Some(text) = files.read(file) else {
        return QuickBuy::NoList;
    };
    let mut command = format!("{first} \"").into_bytes();
    let mut append = |bytes: &[u8]| {
        let room = MAX_COMMAND_LEN - command.len();
        command.extend_from_slice(&bytes[..bytes.len().min(room)]);
    };
    let mut rest = text.as_slice();
    let mut any = false;
    while let Some((word, after)) = next_word(rest) {
        rest = after;
        if skip.is_some_and(|s| word.eq_ignore_ascii_case(s.as_bytes())) {
            continue;
        }
        if std::mem::replace(&mut any, true) {
            append(b" ");
        }
        append(word);
    }
    append(b"\"");
    QuickBuy::Send(String::from_utf8_lossy(&command).into_owned())
}

/// The next word of a text and what follows it (`COM_Parse`): split at white space, `"quoted"`
/// words whole, `{}()',:` each a word of its own, `//` hides the rest of the line.
fn next_word(mut text: &[u8]) -> Option<(&[u8], &[u8])> {
    let single = |c: u8| b"{}()',:".contains(&c);
    // A zero byte ends the text like the end of the file.
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    text = &text[..end];
    loop {
        let start = text.iter().position(|&c| c > b' ')?;
        text = &text[start..];
        if !text.starts_with(b"//") {
            break;
        }
        text = &text[text.iter().position(|&c| c == b'\n')?..];
    }
    if let Some(quoted) = text.strip_prefix(b"\"") {
        return Some(match quoted.iter().position(|&c| c == b'"') {
            Some(i) => (&quoted[..i], &quoted[i + 1..]),
            None => (quoted, &[]),
        });
    }
    let len = if single(text[0]) {
        1
    } else {
        let ends = |&c: &u8| c <= b' ' || single(c);
        text.iter().position(ends).unwrap_or(text.len())
    };
    Some(text.split_at(len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::messages::SvcMessage;
    use cs_proto48::usermsg::CsUserMsg;

    struct Lists(Option<&'static str>);
    impl ResourceFiles for Lists {
        fn exists(&self, _path: &str) -> bool {
            self.0.is_some()
        }
        fn md5(&self, _path: &str) -> Option<[u8; 16]> {
            None
        }
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            assert!(matches!(path, "autobuy.txt" | "rebuy.txt"), "{path}");
            self.0.map(|text| text.as_bytes().to_vec())
        }
    }

    fn init_hud(hud: &mut HudState) {
        let message = SvcMessage::UserMsg {
            id: 64,
            name: "InitHUD".into(),
            decoded: CsUserMsg::InitHud,
        };
        hud.handle(&message, 0.0);
    }

    fn send(text: &str) -> QuickBuy {
        QuickBuy::Send(text.to_string())
    }

    #[test]
    fn the_list_goes_out_once_after_every_init_hud() {
        let files = Lists(Some("// names\r\nm4a1 ak47\r\n\tvest // armour\r\n"));
        let mut hud = HudState::default();
        assert_eq!(command("autobuy", &mut hud, &files), send("cl_autobuy \n"));
        for _ in 0..2 {
            init_hud(&mut hud);
            let list = send("cl_setautobuy \"m4a1 ak47 vest\"");
            assert_eq!(command("AutoBuy now", &mut hud, &files), list);
            assert_eq!(command("autobuy", &mut hud, &files), send("cl_autobuy \n"));
            // The two lists are counted apart.
            let list = send("cl_setrebuy \"m4a1 ak47 vest\"");
            assert_eq!(command("rebuy", &mut hud, &files), list);
            assert_eq!(command("rebuy\n", &mut hud, &files), send("cl_rebuy \n"));
        }
        assert_eq!(command("rebuys", &mut hud, &files), QuickBuy::Other);
        assert_eq!(command("", &mut hud, &files), QuickBuy::Other);
    }

    #[test]
    fn odd_lists_are_sent_like_the_original_does() {
        let first = |name: &str, text| {
            let mut hud = HudState::default();
            init_hud(&mut hud);
            let out = command(name, &mut hud, &Lists(text));
            let later = command(name, &mut hud, &Lists(text));
            assert_eq!(later, send(&format!("cl_{name} \n")));
            out
        };
        assert_eq!(first("autobuy", None), QuickBuy::NoList);
        assert_eq!(first("autobuy", Some("// all")), send("cl_setautobuy \"\""));
        assert_eq!(
            first("rebuy", Some("extracash Armor ExtraCash \"He Grenade\",x")),
            send("cl_setrebuy \"Armor He Grenade , x\"")
        );
        assert_eq!(
            first("autobuy", Some("ExtraCash")),
            send("cl_setautobuy \"ExtraCash\"")
        );
        // Cut at 255 characters, without the closing quote.
        let long: &'static str = Box::leak("deagle ".repeat(60).into_boxed_str());
        let QuickBuy::Send(cut) = first("autobuy", Some(long)) else {
            panic!("a list");
        };
        assert_eq!(cut.len(), 255);
        assert!(cut.starts_with("cl_setautobuy \"deagle deagle ") && !cut.ends_with('"'));
    }
}
