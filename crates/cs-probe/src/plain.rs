//! What a player with the original client sees of a server's messages, and which messages that
//! client could not read.

use std::collections::BTreeSet;

use cs_proto48::messages::{SvcMessage, drc};
use cs_proto48::tempent::TempEffect;
use cs_proto48::usermsg::{CsUserMsg, UserMsgRegistry, encode_cs_usermsg};

/// `MAX_USER_MSG_DATA`: the original client stops with an error above it.
const MAX_USER_MSG_DATA: usize = 192;
/// The buffer of the client's menu text (`MAX_MENU_STRING` 512, HLSDK `menu.cpp`).
const MAX_MENU_TEXT: usize = 511;
/// `MAX_MOTD_LENGTH` (HLSDK `game_shared/vgui_motd.h`).
const MAX_MOTD: usize = 1536;
/// The client copies 128 bytes of a `DRC_CMD_MESSAGE` text (HLSDK `hud_spectator.cpp`).
const MAX_DIRECTOR_TEXT: usize = 127;

fn director_text(data: &[u8]) -> Option<String> {
    let text = data.get(30..).filter(|_| data[0] == drc::CMD_MESSAGE)?;
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    Some(String::from_utf8_lossy(&text[..end]).into_owned())
}

/// Reads every message of one connection in order.
pub struct PlainCheck {
    stock: BTreeSet<String>,
    menu: usize,
    motd: usize,
}

impl Default for PlainCheck {
    fn default() -> Self {
        let stock = UserMsgRegistry::cs16_default();
        Self {
            stock: stock.iter().map(|d| d.name.clone()).collect(),
            menu: 0,
            motd: 0,
        }
    }
}

impl PlainCheck {
    /// Why the original client cannot read `msg`, if it cannot.
    pub fn problem(&mut self, msg: &SvcMessage) -> Option<String> {
        match msg {
            SvcMessage::UserMsg { name, decoded, .. } => {
                if !self.stock.contains(name) {
                    return Some(format!("unknown user message {name}"));
                }
                let bytes = encode_cs_usermsg(decoded).1.len();
                if bytes > MAX_USER_MSG_DATA {
                    return Some(format!("{name} of {bytes} bytes"));
                }
                match decoded {
                    CsUserMsg::ShowMenu {
                        multipart, text, ..
                    } => {
                        self.menu += text.len();
                        let whole = self.menu;
                        if !multipart {
                            self.menu = 0;
                        }
                        (whole > MAX_MENU_TEXT).then(|| format!("a menu of {whole} bytes"))
                    }
                    CsUserMsg::Motd { finished, text } => {
                        self.motd += text.len();
                        let whole = self.motd;
                        if *finished {
                            self.motd = 0;
                        }
                        (whole > MAX_MOTD).then(|| format!("a MOTD of {whole} bytes"))
                    }
                    _ => None,
                }
            }
            SvcMessage::ResourceList { resources, .. } => resources
                .iter()
                .find(|r| r.filename.ends_with(".wasm") || r.filename.ends_with(".csmod"))
                .map(|r| format!("{} in the resource list", r.filename)),
            SvcMessage::Director(data) => director_text(data)
                .filter(|t| t.len() > MAX_DIRECTOR_TEXT)
                .map(|t| format!("a DHUD text of {} bytes", t.len())),
            SvcMessage::TempEntity { te_type, raw } => TempEffect::parse(*te_type, raw)
                .err()
                .map(|e| format!("temporary entity {te_type}: {e}")),
            _ => None,
        }
    }
}

/// The message as a player notices it, in one line; `None` for what is not aimed at a player.
pub fn shown(msg: &SvcMessage) -> Option<String> {
    Some(match msg {
        SvcMessage::Print(text) => format!("console: {}", text.trim_end()),
        SvcMessage::CenterPrint(text) => format!("center: {text}"),
        SvcMessage::StuffText(text) => format!("stufftext: {}", text.trim_end()),
        SvcMessage::Disconnect(text) => format!("disconnect: {text}"),
        SvcMessage::SetView(entity) => format!("view: {entity}"),
        SvcMessage::Director(data) => format!("dhud: {}", director_text(data)?),
        SvcMessage::TempEntity { te_type, raw } => match TempEffect::parse(*te_type, raw) {
            Ok(TempEffect::TextMessage {
                channel,
                x,
                y,
                text,
                ..
            }) => {
                let [x, y] = [x, y].map(|v| f32::from(v) / 8192.0);
                format!("hud {channel} at {x:.2} {y:.2}: {text}")
            }
            _ => format!("effect: {te_type}"),
        },
        SvcMessage::UserMsg { decoded, .. } => match decoded {
            CsUserMsg::SayText { text, params, .. } => format!("chat: {text} {params:?}"),
            CsUserMsg::TextMsg {
                dest,
                message,
                params,
            } => format!("text {dest}: {message} {params:?}"),
            CsUserMsg::ShowMenu {
                keys_bitmask, text, ..
            } => format!("menu {keys_bitmask:#x}: {text}"),
            CsUserMsg::Motd { text, .. } => format!("motd: {text}"),
            CsUserMsg::ServerName(name) => format!("window title: {name}"),
            CsUserMsg::BarTime(seconds) => format!("bar: {seconds} s"),
            CsUserMsg::ScreenFade { .. } => "screen fade".to_string(),
            CsUserMsg::ScreenShake { .. } => "screen shake".to_string(),
            CsUserMsg::ResetHud => "reset".to_string(),
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(name: &str, decoded: CsUserMsg) -> SvcMessage {
        SvcMessage::UserMsg {
            id: 100,
            name: name.to_string(),
            decoded,
        }
    }

    fn menu(text: &str, multipart: bool) -> SvcMessage {
        user(
            "ShowMenu",
            CsUserMsg::ShowMenu {
                keys_bitmask: 1,
                display_time: -1,
                multipart,
                text: text.to_string(),
            },
        )
    }

    #[test]
    fn what_the_original_client_cannot_read_is_named() {
        let mut check = PlainCheck::default();
        let part = "x".repeat(170);
        assert_eq!(check.problem(&menu(&part, true)), None);
        assert_eq!(check.problem(&menu(&part, true)), None);
        assert_eq!(check.problem(&menu(&part, false)), None);
        assert_eq!(check.problem(&menu(&part, false)), None);
        let long = menu(&"x".repeat(200), false);
        assert!(check.problem(&long).unwrap().starts_with("ShowMenu of"));
        let own = CsUserMsg::Unknown {
            name: "csdm_hud".to_string(),
            payload: vec![1, 0],
        };
        let own = check.problem(&user("csdm_hud", own));
        assert_eq!(own.unwrap(), "unknown user message csdm_hud");
    }
}
