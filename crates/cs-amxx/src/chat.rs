//! Text to clients: `client_print`, `client_print_color`, `console_print`.

use cs_engine::{EngineApi, MsgDest};

use crate::messages::own_message;
use crate::natives::{AmxxNativeDispatch, PRINT_CENTER};
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const PRINT_NOTIFY: i32 = 1;
const PRINT_CONSOLE: i32 = 2;

/// What fits into one message behind its format `%s`.
const MESSAGE_TEXT: usize = 187;
/// A console line of a client, without its two line ends.
const CLIENT_LINE: usize = 125;
const SERVER_LINE: usize = 254;

/// The colours `print_team_grey`, `_red` and `_blue` ask for are those of three players nobody is.
const TEAM_COLOURS: [&str; 3] = ["SPECTATOR", "TERRORIST", "CT"];
const FIRST_COLOUR: i32 = 33;

/// Cuts a text, never inside a character.
fn cut(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
}

/// `TextMsg` or `SayText`: a number, the format and the text.
fn send_text(eng: &mut EngineApi<'_>, slot: u8, message: &str, number: u8, text: &str) {
    let mut bytes = vec![number];
    bytes.extend(b"%s\0");
    bytes.extend(cut(text, MESSAGE_TEXT).bytes().chain([0]));
    own_message(|| eng.send_raw_usermsg(MsgDest::One(slot), message, &bytes));
}

/// `client_print` to one client: `kind` as `print_notify`, `print_console`, `print_chat` and
/// `print_center`.
pub fn client_print(eng: &mut EngineApi<'_>, slot: u8, kind: i32, text: &str) -> i32 {
    let text = match kind {
        PRINT_CENTER => format!("{}\n", text.replace('\n', "\r")),
        PRINT_NOTIFY | PRINT_CONSOLE => format!("{}\n\n", cut(text, CLIENT_LINE)),
        _ => format!("{text}\n"),
    };
    send_text(eng, slot, "TextMsg", kind as u8, &text);
    text.len() as i32
}

fn client_print_color(eng: &mut EngineApi<'_>, slot: u8, sender: i32, text: &str) -> i32 {
    let coloured = text.bytes().next().is_some_and(|b| b <= 4);
    let mark = if coloured || text.is_empty() {
        ""
    } else {
        "\x01"
    };
    let text = format!("{mark}{text}");
    let text = cut(&text, MESSAGE_TEXT);
    if let Some(team) = TEAM_COLOURS.get((sender - FIRST_COLOUR) as usize) {
        let mut info = vec![sender as u8];
        info.extend(team.bytes().chain([0]));
        own_message(|| eng.send_raw_usermsg(MsgDest::One(slot), "TeamInfo", &info));
    }
    let sender = if sender == 0 {
        i32::from(slot) + 1
    } else {
        sender
    };
    send_text(eng, slot, "SayText", sender as u8, text);
    text.len() as i32
}

impl AmxxNativeDispatch<'_, '_> {
    /// Sends a text of parameter 3 to the people an argument means, each in their own language.
    fn tell(
        &mut self,
        vm: &mut PawnVm,
        p: i32,
        send: impl Fn(&mut EngineApi<'_>, u8, &str) -> i32,
    ) -> Res {
        let id = vm.param(p, 1)?;
        let slots = match id {
            0 => 0..self.eng.max_clients(),
            _ => match self.valid_slot(id) {
                Some(slot) => slot..slot + 1,
                None => return Err(AmxError::Native(format!("Invalid player id {id}"))),
            },
        };
        let mut len = 0;
        for slot in slots {
            if self.connected_slot(i32::from(slot) + 1).is_none() || self.eng.is_fake_client(slot) {
                continue;
            }
            let text = self.state.format_str(vm, p, 3, 4, Some(slot))?;
            len = send(self.eng, slot, &text);
        }
        Ok(len)
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("client_print", |d, vm, p| {
        let kind = vm.param(p, 2)?;
        d.tell(vm, p, |eng, slot, text| client_print(eng, slot, kind, text))
    }),
    ("client_print_color", |d, vm, p| {
        let sender = match vm.param(p, 2)? {
            s if s < -3 || s > i32::from(d.eng.max_clients()) => 0,
            s if s < 0 => FIRST_COLOUR - 1 - s,
            s => s,
        };
        d.tell(vm, p, |eng, slot, text| {
            client_print_color(eng, slot, sender, text)
        })
    }),
    ("console_print", |d, vm, p| {
        let slot = d.valid_slot(vm.param(p, 1)?);
        let text = d.state.format_str(vm, p, 2, 3, slot)?;
        let Some(slot) = slot else {
            let text = cut(&text, SERVER_LINE);
            d.state.print_console(text);
            return Ok(text.len() as i32 + 1);
        };
        if d.connected_slot(i32::from(slot) + 1).is_none() || d.eng.is_fake_client(slot) {
            return Ok(text.len() as i32);
        }
        Ok(client_print(d.eng, slot, PRINT_CONSOLE, &text))
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_between_characters() {
        assert_eq!(cut("abc", 5), "abc");
        assert_eq!(cut("abc", 2), "ab");
        assert_eq!(cut("a\u{43f}\u{440}", 4), "a\u{43f}");
    }
}
