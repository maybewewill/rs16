//! Titled screen messages: `HudText`, `titles.txt` entries, `TE_TEXTMESSAGE` and the spectator hint
//! (`CHudMessage`, client.dll 0x100369f0 and 0x10037090).

use cs_assets::scheme::LocalizationTable;
use cs_assets::vgui_scripts::TitleEntry;
use cs_clientcore::screen_text::ScreenText;

/// The client's own look of a `#` hint (client.dll 0x10036e70 and 0x100ac9c0).
pub fn hint(raw: &str, holdtime: f32) -> ScreenText {
    ScreenText {
        text: raw.to_string(),
        position: [-1.0, 0.7],
        effect: 2,
        color1: [40, 255, 40],
        color2: [0, 255, 0],
        fadein: 0.01,
        fadeout: 0.7,
        holdtime,
        fxtime: 0.07,
    }
}

/// A `HudText` message. `styled` is its style byte: it replaces the look of a `#` title, which
/// then stays one second for each 25 characters of the title's text.
pub fn from_title(name: &str, title: &TitleEntry, styled: bool) -> ScreenText {
    if styled && name.starts_with('#') {
        let holdtime = if name == "#Spec_Duck" {
            6.0
        } else {
            ((title.text.len() / 25) as f32).max(1.0)
        };
        return hint(&title.text, holdtime);
    }
    let rgb = |c: [u8; 4]| [c[0], c[1], c[2]];
    ScreenText {
        text: title.text.clone(),
        position: title.position,
        effect: title.effect,
        color1: rgb(title.color),
        color2: rgb(title.color2),
        fadein: title.fadein,
        fadeout: title.fadeout,
        holdtime: title.holdtime,
        fxtime: title.fxtime,
    }
}

/// What a text of the server says: one that begins with `#` is as a whole the name of a
/// translation, and an unknown name shows nothing (client.dll 0x10037090).
pub fn shown_text(raw: &str, loc: Option<&LocalizationTable>) -> String {
    if !raw.starts_with('#') {
        return raw.to_string();
    }
    let name = raw.strip_suffix(['\n', '\r']).unwrap_or(raw);
    let Some(loc) = loc else {
        return String::new();
    };
    match loc.resolve(name) {
        same if same == name => String::new(),
        found => loc.with_returns(found).to_string(),
    }
}

/// The colours added to the picture for the `count` characters; black is nothing.
pub fn colors(message: &ScreenText, count: usize, elapsed: f32) -> Vec<[u8; 3]> {
    // The original adds the time of each character up in a `float`.
    let mut shown_at = 0.0_f32;
    let each = (0..count).map(|_| {
        shown_at += message.fadein;
        char_color(message, shown_at, count, elapsed)
    });
    each.collect()
}

fn char_color(message: &ScreenText, shown_at: f32, count: usize, elapsed: f32) -> [u8; 3] {
    let faded = |since: f32| {
        if message.fadeout > 0.0 {
            (since / message.fadeout * 255.0) as i32
        } else {
            0
        }
    };
    let (target, blend) = if message.effect == 2 {
        let fade_at = count as f32 * message.fadein + message.holdtime;
        if shown_at > elapsed {
            return [0; 3];
        }
        let shown = elapsed - shown_at;
        if elapsed > fade_at {
            ([0; 3], faded(elapsed - fade_at))
        } else if shown > message.fxtime || message.fxtime <= 0.0 {
            ([0; 3], 0)
        } else {
            let blend = 255.0 - (shown / message.fxtime * 255.0 + 0.5);
            (message.color2, blend as i32)
        }
    } else {
        let fade_at = message.fadein + message.holdtime;
        let blend = if message.fadein > elapsed {
            ((message.fadein - elapsed) / message.fadein * 255.0) as i32
        } else if elapsed > fade_at {
            if message.fadeout > 0.0 {
                faded(elapsed - fade_at)
            } else {
                255
            }
        } else {
            0
        };
        ([0; 3], blend)
    };
    let blend = blend.clamp(0, 255);
    std::array::from_fn(|c| {
        let (from, to) = (i32::from(message.color1[c]), i32::from(target[c]));
        ((from * (255 - blend) + to * blend) >> 8) as u8
    })
}

/// Whether a flickering message is drawn with its second colour as well, in one of ten frames.
pub fn flickers(message: &ScreenText, elapsed: f32) -> bool {
    message.effect == 1
        && elapsed
            .to_bits()
            .wrapping_mul(0x9e37_79b1)
            .rotate_left(11)
            .is_multiple_of(10)
}

/// Where a block or line of `size` pixels starts on an axis of `screen` pixels. `block` is the
/// size that counts for positions from the far edge.
pub fn message_start(position: f32, screen: f32, size: f32, block: f32) -> f32 {
    let start = if position == -1.0 {
        (screen - size) / 2.0
    } else if position >= 0.0 {
        screen * position
    } else {
        (1.0 + position) * screen - block
    }
    .trunc();
    if start + size > screen {
        screen - size
    } else {
        start.max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanned_message_writes_holds_and_fades_like_retail() {
        // `#Spec_Duck`: 0.01 s a character, 0.07 s from colour 2 to colour 1, 6 s, 0.7 s.
        let m = hint("#Spec_Duck", 6.0);
        let color = |index: usize, elapsed| colors(&m, 44, elapsed)[index];
        assert_eq!(color(3, 0.035), [0; 3]);
        let new = color(3, 0.041);
        assert!(new[1] >= 253 && new[0] < 3, "{new:?}");
        // The engine divides by 256, so full colour is one lower.
        assert_eq!(color(3, 1.0), [39, 254, 39]);
        assert_eq!(color(43, 6.4), [39, 254, 39]);
        let half = color(0, 6.44 + 0.35);
        assert!(half[1].abs_diff(127) <= 1, "{half:?}");
        // The end counts the characters of the token, not of the shown text.
        assert!(6.79 < m.duration());
        assert!(6.81 > m.duration());
    }

    #[test]
    fn faded_message_fades_in_and_out() {
        let m = ScreenText {
            effect: 0,
            fadein: 1.0,
            holdtime: 2.0,
            fadeout: 1.0,
            color1: [200, 100, 0],
            ..hint("x", 0.0)
        };
        let color = |elapsed| colors(&m, 1, elapsed)[0];
        assert_eq!(color(0.0), [0; 3]);
        assert_eq!(color(2.0), [199, 99, 0]);
        assert!(color(0.5)[0].abs_diff(100) <= 1);
        assert!(color(3.5)[0].abs_diff(100) <= 1);
        assert_eq!(m.duration(), 4.0);
        assert!(!flickers(&m, 1.0));
        let flicker = ScreenText { effect: 1, ..m };
        let frames = (0..1000).filter(|i| flickers(&flicker, *i as f32 * 0.01));
        assert!((50..200).contains(&frames.count()));
    }

    #[test]
    fn style_byte_gives_hints_the_clients_look() {
        let title = TitleEntry {
            name: "Hint_lost_money".into(),
            position: [0.1, 0.2],
            effect: 0,
            color: [1, 2, 3, 4],
            color2: [5, 6, 7, 8],
            fadein: 1.0,
            fadeout: 1.0,
            holdtime: 9.0,
            fxtime: 1.0,
            text: "#Cstrike_TitlesTXT_Hint_lost_money_for_that_and_this".into(),
        };
        let styled = from_title("#Hint_lost_money", &title, true);
        assert_eq!(styled, hint(&title.text, 2.0));
        let plain = from_title("#Hint_lost_money", &title, false);
        assert_eq!((plain.effect, plain.color2), (0, [5, 6, 7]));
        assert_eq!(plain, from_title("Hint_lost_money", &title, true));
    }

    #[test]
    fn positions_centre_or_count_from_an_edge() {
        assert_eq!(message_start(-1.0, 1280.0, 425.0, 425.0), 427.0);
        assert_eq!(message_start(0.7, 800.0, 16.0, 16.0), 560.0);
        assert_eq!(message_start(-0.1, 1280.0, 100.0, 200.0), 952.0);
        assert_eq!(message_start(0.99, 800.0, 48.0, 48.0), 752.0);
        assert_eq!(message_start(-1.0, 100.0, 300.0, 300.0), -200.0);
    }

    #[test]
    fn a_name_of_a_translation_counts_as_a_whole() {
        let mut loc = LocalizationTable::default();
        loc.insert_text("\"Tokens\" { \"Bomb\" \"The bomb\" }");
        let shown = |raw| shown_text(raw, Some(&loc));
        assert_eq!(shown("#Bomb\n"), "The bomb");
        assert_eq!(shown("#Bomb is here"), "");
        assert_eq!(shown("#1 of 5"), "");
        assert_eq!(shown("You are #1, #Bomb"), "You are #1, #Bomb");
        assert_eq!(shown_text("#Bomb", None), "");
    }
}
