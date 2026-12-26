//! Whether the original client can read a message that a plugin wrote or changed.
//!
//! The client trusts its server: it copies texts into buffers of a fixed size, takes numbers of
//! players, weapons and ammunition as places in its lists and stops with an error at a model it
//! was not told of. The game never sends such values, so nothing here is asked about its messages.
//!
//! The limits are those of the buffers and lists of HLSDK `cl_dll` (`death.cpp`, `ammo.cpp`,
//! `ammohistory.h`, `statusbar.cpp`, `status_icons.cpp`, `text_message.cpp`), rounded down where
//! the client of Counter-Strike may differ.

use crate::bitbuf::MsgReader;
use crate::messages::svc;
use crate::tempent::{self, te};

/// `MAX_USER_MSG_DATA`: the original client stops with an error above it.
pub const MAX_USER_MSG_DATA: usize = 192;
/// `clgame.dll` keeps 511 bytes of the text of `TE_TEXTMESSAGE`.
const MAX_HUD_TEXT: usize = 511;
/// Texts that may follow each other at the end of a message (`#text`, then what goes into it).
const MAX_PARAMS: usize = 4;

/// The highest value of a number, or the most bytes of a text, by the place of the field.
type Limits = &'static [(usize, i32)];

/// The user messages of the game: their fields, one letter each as in [`tempent::fields`] with `h`
/// for a signed byte and `l` for four bytes. What follows `?` can be left out as a whole, `*` lets
/// the text before it come again. Not here: messages that only mean something to the game itself.
const USER: &[(&str, &str, Limits)] = &[
    ("CurWeapon", "bbh", &[(1, 31)]),
    ("Geiger", "b", &[]),
    ("Flashlight", "bb", &[(1, 100)]),
    ("FlashBat", "b", &[(0, 100)]),
    ("Health", "b", &[]),
    ("Damage", "bblccc", &[]),
    ("Battery", "s", &[]),
    ("Train", "b", &[]),
    ("HudTextPro", "t?b", &[]),
    ("HudText", "t?b", &[]),
    // 33 to 35 are the colours of the teams without a player (`client_print_color`).
    ("SayText", "bt?t*", &[(0, 35)]),
    ("TextMsg", "bt?t*", &[(0, 5), (1, 127), (2, 127)]),
    (
        "WeaponList",
        "tbbbbbbbb",
        &[(0, 63), (1, 31), (3, 31), (5, 4), (6, 19), (7, 31)],
    ),
    ("ResetHUD", "", &[]),
    ("InitHUD", "", &[]),
    ("ViewMode", "", &[]),
    ("GameTitle", "b", &[]),
    ("DeathMsg", "bbbt", &[(0, 32), (1, 32), (3, 29)]),
    ("ScoreAttrib", "bb", &[(0, 32)]),
    ("ScoreInfo", "bssss", &[(0, 32)]),
    ("TeamInfo", "bt", &[(0, 35), (1, 15)]),
    ("TeamScore", "ts", &[(0, 15)]),
    ("GameMode", "b", &[]),
    ("MOTD", "bt", &[]),
    ("ServerName", "t", &[(0, 63)]),
    ("AmmoPickup", "bb", &[(0, 31)]),
    ("WeapPickup", "b", &[(0, 31)]),
    ("ItemPickup", "t", &[(0, 31)]),
    ("HideWeapon", "b", &[]),
    ("SetFOV", "b", &[]),
    ("ShowMenu", "shbt", &[]),
    ("ScreenShake", "sss", &[]),
    ("ScreenFade", "sssbbbb", &[]),
    ("AmmoX", "bb", &[(0, 31)]),
    ("SendAudio", "bts", &[(0, 32), (1, 63)]),
    ("RoundTime", "s", &[]),
    ("Money", "lb", &[]),
    ("ArmorType", "b", &[]),
    ("BlinkAcct", "b", &[]),
    ("StatusValue", "bs", &[(0, 7)]),
    ("StatusText", "bt", &[(0, 1), (1, 127)]),
    ("StatusIcon", "bt?bbb", &[(1, 23)]),
    ("BarTime", "s", &[]),
    ("ReloadSound", "bb", &[]),
    ("Crosshair", "b", &[]),
    ("NVGToggle", "b", &[]),
    ("Radar", "bccc", &[(0, 32)]),
    ("Spectator", "bb", &[(0, 32)]),
    ("VGUIMenu", "bshb?t", &[]),
    ("AllowSpec", "b", &[]),
    ("BombDrop", "cccb", &[]),
    ("BombPickup", "", &[]),
    ("HostagePos", "bbccc", &[(1, 11)]),
    ("HostageK", "b", &[(0, 11)]),
    ("HLTV", "bb", &[(0, 32)]),
    ("SpecHealth", "b", &[]),
    ("ForceCam", "bbb", &[]),
    ("ADStop", "", &[]),
    ("ReceiveW", "b", &[]),
    ("ShadowIdx", "l", &[]),
    ("TaskTime", "sbb", &[]),
    ("Scenario", "b?tb?ss", &[(1, 23)]),
    ("BotVoice", "bb", &[(1, 32)]),
    ("BuyClose", "", &[]),
    ("SpecHealth2", "bb", &[(1, 32)]),
    ("BarTime2", "ss", &[]),
    ("ItemStatus", "b", &[]),
    ("Location", "bt", &[(0, 32), (1, 31)]),
    // The last four bytes are the density, a number with a fraction.
    ("Fog", "bbbbbbb", &[]),
    ("ShowTimer", "", &[]),
    ("Account", "bl", &[(0, 32)]),
    ("HealthInfo", "bl", &[(0, 32)]),
];

/// The fields of a user message that plugins may write, in the letters of `USER`.
pub fn user_fields(name: &str) -> Option<&'static str> {
    USER.iter().find(|m| m.0 == name).map(|m| m.1)
}

/// The letters for `count` values of a message with `fields`; `None` when that many do not fit.
pub fn letters(fields: &str, count: usize) -> Option<Vec<u8>> {
    let mut found = Vec::with_capacity(count);
    for letter in fields.bytes() {
        match letter {
            b'?' if found.len() == count => break,
            b'?' => {}
            b'*' => {
                let before = *found.last()?;
                let most = found.len() + MAX_PARAMS - 1;
                found.resize(count.clamp(found.len(), most), before);
            }
            _ => found.push(letter),
        }
    }
    (found.len() == count).then_some(found)
}

/// One field of a payload: a number, or the length of a text and the text.
struct Read {
    number: i32,
    text: Option<String>,
}

fn read(r: &mut MsgReader<'_>, letter: u8) -> Option<Read> {
    let number = match letter {
        b'b' | b'a' => r.read_u8().ok()?.into(),
        b'h' => r.read_i8().ok()?.into(),
        b's' | b'c' => r.read_i16().ok()?.into(),
        b'l' => r.read_i32().ok()?,
        _ => {
            // A text without its end would take in what follows the message.
            r.remaining_slice().contains(&0).then_some(())?;
            let before = r.remaining();
            let text = r.read_str_raw().ok()?;
            return Some(Read {
                number: (before - r.remaining() - 1) as i32,
                text: Some(text),
            });
        }
    };
    Some(Read { number, text: None })
}

/// Reads `payload` by `fields`, whole.
fn read_all(fields: &str, payload: &[u8]) -> Option<Vec<Read>> {
    let mut r = MsgReader::new(payload);
    let mut found = Vec::new();
    let mut last = 0;
    for letter in fields.bytes() {
        match letter {
            b'?' if r.remaining() == 0 => break,
            b'?' => {}
            b'*' => {
                for _ in 1..MAX_PARAMS {
                    if r.remaining() > 0 {
                        found.push(read(&mut r, last)?);
                    }
                }
            }
            _ => {
                found.push(read(&mut r, letter)?);
                last = letter;
            }
        }
    }
    (r.remaining() == 0).then_some(found)
}

fn within(fields: &[Read], limits: Limits) -> Result<(), String> {
    for (at, most) in limits {
        let Some(field) = fields.get(*at) else {
            continue;
        };
        if field.number < 0 || field.number > *most {
            let n = at + 1;
            return Err(match field.text {
                Some(_) => format!("value {n} can have at most {most} bytes"),
                None => format!("value {n} is {}, not 0 to {most}", field.number),
            });
        }
    }
    Ok(())
}

/// Why the original client must not get the user message `name` with `payload`, if so.
pub fn check_user(name: &str, payload: &[u8]) -> Result<(), String> {
    let (_, fields, limits) = USER
        .iter()
        .find(|m| m.0 == name)
        .ok_or_else(|| format!("plugins cannot write the message `{name}`"))?;
    if payload.len() > MAX_USER_MSG_DATA {
        let bytes = payload.len();
        return Err(format!("{bytes} bytes, {MAX_USER_MSG_DATA} are the most"));
    }
    let values = read_all(fields, payload)
        .ok_or_else(|| format!("the values are not those of the message: {fields}"))?;
    within(&values, limits)?;
    match name {
        // The client puts the parts together in a buffer that only the game keeps count of.
        "ShowMenu" if values[2].number != 0 => Err("a menu in parts: use a menu call".into()),
        "MOTD" if values[0].number != 1 => Err("a text in parts: use `show_motd`".into()),
        // The first text is a format for the others.
        "TextMsg" => {
            let text = values[1].text.as_deref().unwrap_or_default();
            let rest = text.replace("%%", "");
            let places = rest.matches("%s").count();
            if places != rest.matches('%').count() || places > MAX_PARAMS {
                return Err("the text can have `%s` four times, and `%%`".into());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// What the server has told its clients of.
pub struct Known<'a> {
    pub model: &'a dyn Fn(u16) -> Option<&'a str>,
    pub decals: usize,
    pub entities: usize,
}

/// What a number in a temporary entity stands for.
#[derive(Clone, Copy)]
enum Is {
    Sprite,
    Model,
    Decal,
    /// The decals from 256 on.
    HighDecal,
    Player,
    Entity,
}

fn meanings(te_type: u8) -> &'static [(usize, Is)] {
    use Is::*;
    match te_type {
        te::BEAMPOINTS | te::BEAMTORUS | te::BEAMDISK | te::BEAMCYLINDER => &[(6, Sprite)],
        te::BEAMENTPOINT => &[(0, Entity), (4, Sprite)],
        te::BEAMENTS | te::BEAMRING => &[(0, Entity), (1, Entity), (2, Sprite)],
        te::EXPLOSION | te::GLOWSPRITE | te::SMOKE | te::SPRITE | te::LARGEFUNNEL => &[(3, Sprite)],
        te::LIGHTNING => &[(9, Sprite)],
        te::BSPDECAL => &[(3, Decal), (4, Entity), (5, Model)],
        te::SPRITETRAIL | te::SPRITE_SPRAY | te::SPRAY => &[(6, Sprite)],
        te::BEAMSPRITE => &[(6, Sprite), (7, Sprite)],
        te::BEAMFOLLOW | te::FIZZ => &[(0, Entity), (1, Sprite)],
        te::PLAYERSPRITES => &[(0, Player), (1, Sprite)],
        te::ELIGHT | te::KILLBEAM => &[(0, Entity)],
        te::DECAL => &[(3, Decal), (4, Entity)],
        te::DECALHIGH => &[(3, HighDecal), (4, Entity)],
        te::WORLDDECAL => &[(3, Decal)],
        te::WORLDDECALHIGH => &[(3, HighDecal)],
        te::GUNSHOTDECAL => &[(3, Entity), (4, Decal)],
        te::PLAYERDECAL => &[(0, Player), (4, Entity), (5, Decal)],
        te::MODEL => &[(7, Model)],
        te::EXPLODEMODEL => &[(4, Model)],
        te::BREAKMODEL => &[(10, Model)],
        te::BUBBLES | te::BUBBLETRAIL => &[(7, Sprite)],
        te::BLOODSPRITE => &[(3, Sprite), (4, Sprite)],
        te::PROJECTILE => &[(6, Model)],
        te::FIREFIELD => &[(4, Sprite)],
        te::PLAYERATTACHMENT => &[(0, Player), (2, Model)],
        te::KILLPLAYERATTACHMENTS => &[(0, Player)],
        te::MULTIGUNSHOT => &[(9, Decal)],
        _ => &[],
    }
}

fn check_temp_entity(payload: &[u8], known: &Known<'_>) -> Result<(), String> {
    let (&te_type, rest) = payload.split_first().ok_or("the type is missing")?;
    let fields = tempent::fields(te_type, rest)
        .ok_or_else(|| format!("there is no temporary entity {te_type}"))?;
    let values = read_all(fields, rest)
        .ok_or_else(|| format!("the values are not those of the type: {fields}"))?;
    for (at, is) in meanings(te_type) {
        let Some(value) = values.get(*at) else {
            continue;
        };
        // An entity can have the number of an attachment in the upper four bits.
        let number = usize::from(value.number as u16);
        let model = || (known.model)(number as u16);
        let (fine, wanted) = match is {
            Is::Sprite => (
                model().is_some_and(|m| m.ends_with(".spr")),
                "a sprite that was precached",
            ),
            Is::Model => (model().is_some(), "a model that was precached"),
            Is::Decal => (number < known.decals, "a decal"),
            Is::HighDecal => (number + 256 < known.decals, "a decal from 256 on"),
            Is::Player => ((1..=32).contains(&number), "a player from 1 to 32"),
            Is::Entity => (number & 0xfff < known.entities, "an entity"),
        };
        if !fine {
            // Counted with the type, as the plugin wrote them.
            return Err(format!("value {} is {number}, not {wanted}", at + 2));
        }
    }
    let text = values.last().filter(|v| v.text.is_some());
    if text.is_some_and(|t| t.number as usize > MAX_HUD_TEXT) {
        return Err(format!("a text can have at most {MAX_HUD_TEXT} bytes"));
    }
    Ok(())
}

/// The fields of a message of the engine that plugins may write; those of a temporary entity
/// begin with its type and depend on `payload`.
pub fn engine_fields(number: u8, payload: &[u8]) -> Option<String> {
    match number {
        svc::TEMP_ENTITY => {
            let (&te_type, rest) = payload.split_first()?;
            Some(format!("b{}", tempent::fields(te_type, rest)?))
        }
        svc::WEAPONANIM => Some("bb".into()),
        svc::ROOMTYPE => Some("s".into()),
        svc::INTERMISSION => Some(String::new()),
        _ => None,
    }
}

/// [`check_user`] for a message of the engine itself.
pub fn check_engine(number: u8, payload: &[u8], known: &Known<'_>) -> Result<(), String> {
    if number == svc::TEMP_ENTITY {
        return check_temp_entity(payload, known);
    }
    let fields = engine_fields(number, payload)
        .ok_or_else(|| format!("plugins cannot write the message {number}"))?;
    let values =
        read_all(&fields, payload).ok_or("the values are not those of the message".to_string())?;
    // `room_type`: the client has 29 of them.
    let limits: Limits = if number == svc::ROOMTYPE {
        &[(0, 28)]
    } else {
        &[]
    };
    within(&values, limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitbuf::MsgWriter;
    use crate::usermsg::{UserMsgRegistry, decode_cs_usermsg, encode_cs_usermsg};

    fn sample(letters: &[u8]) -> Vec<u8> {
        let mut w = MsgWriter::new();
        for letter in letters {
            match letter {
                b'b' | b'a' => w.write_u8(1),
                b'h' => w.write_i8(1),
                b's' => w.write_i16(1),
                b'c' => w.write_coord(1.0),
                b'l' => w.write_i32(1),
                _ => w.write_str("ab"),
            }
        }
        w.into_bytes()
    }

    #[test]
    fn the_layouts_are_those_of_the_messages() {
        let stock = UserMsgRegistry::cs16_default();
        for (name, fields, _) in USER {
            let size = stock.iter().find(|d| d.name == *name).unwrap().size;
            let all = fields.replace(['?', '*'], "");
            let payload = sample(all.as_bytes());
            assert!(size < 0 || size as usize == payload.len(), "{name}");
            let read = decode_cs_usermsg(name, &payload).unwrap();
            assert_eq!(encode_cs_usermsg(&read), (*name, payload.clone()));
            // A menu in one part and the last part of a text.
            let mut payload = payload;
            if *name == "ShowMenu" {
                payload[3] = 0;
            }
            assert_eq!(check_user(name, &payload), Ok(()), "{name}");
            payload.push(1);
            if !fields.ends_with('*') {
                assert!(check_user(name, &payload).is_err(), "{name} with more");
            }
            payload.truncate(payload.len().saturating_sub(3));
            if !all.is_empty() && !fields.contains('?') {
                assert!(check_user(name, &payload).is_err(), "{name} with less");
            }
        }
    }

    #[test]
    fn values_that_can_be_left_out() {
        assert_eq!(letters("bt?bbb", 2).unwrap(), b"bt");
        assert_eq!(letters("bt?bbb", 5).unwrap(), b"btbbb");
        assert_eq!(letters("bt?bbb", 3), None);
        assert_eq!(letters("bt?t*", 2).unwrap(), b"bt");
        assert_eq!(letters("bt?t*", 6).unwrap(), b"bttttt");
        assert_eq!(letters("bt?t*", 7), None);
        assert_eq!(letters("b?tb?ss", 3).unwrap(), b"btb");
        assert_eq!(letters("", 0).unwrap(), b"");
        assert_eq!(letters("", 1), None);
    }

    fn user(name: &str, write: impl FnOnce(&mut MsgWriter)) -> Result<(), String> {
        let mut w = MsgWriter::new();
        write(&mut w);
        check_user(name, &w.into_bytes())
    }

    #[test]
    fn what_would_end_the_client_is_refused() {
        let death = |killer, weapon: &str| {
            user("DeathMsg", |w| {
                w.write_bytes(&[killer, 1, 0]);
                w.write_str(weapon);
            })
        };
        assert_eq!(death(32, "ak47"), Ok(()));
        assert!(death(33, "ak47").is_err());
        assert!(death(1, &"x".repeat(30)).is_err());
        let text = |text: &str| {
            user("TextMsg", |w| {
                w.write_u8(4);
                w.write_str(text);
            })
        };
        assert_eq!(text("100%% for %s"), Ok(()));
        assert!(text("%n").is_err());
        assert!(text("%s%s%s%s%s").is_err());
        assert!(check_user("AmmoX", &[32, 1]).is_err());
        assert!(check_user("SayText", &[1, b'a']).is_err(), "no end");
        assert!(check_user("TutorText", &[]).is_err());
        assert!(check_user("HudText", &[b'a'; 193]).is_err());
    }

    #[test]
    fn effects_need_what_the_client_was_told_of() {
        let model = |n| match n {
            1 => Some("maps/de_dust2.bsp"),
            2 => Some("sprites/smoke.spr"),
            _ => None,
        };
        let known = Known {
            model: &model,
            decals: 200,
            entities: 900,
        };
        let sprite = |n: u8| {
            let mut data = vec![te::SPRITE];
            data.extend([0; 6]);
            data.extend([n, 0, 10, 200]);
            check_engine(svc::TEMP_ENTITY, &data, &known)
        };
        assert_eq!(sprite(2), Ok(()));
        assert!(sprite(1).unwrap_err().starts_with("value 5 is 1"));
        assert!(sprite(3).is_err());
        let decal = |n: u8| {
            let data = [te::WORLDDECAL, 0, 0, 0, 0, 0, 0, n];
            check_engine(svc::TEMP_ENTITY, &data, &known)
        };
        assert_eq!((decal(199), decal(200).is_ok()), (Ok(()), false));
        assert!(check_engine(svc::TEMP_ENTITY, &[16], &known).is_err());
        assert!(check_engine(svc::TEMP_ENTITY, &[], &known).is_err());
        assert!(check_engine(svc::ROOMTYPE, &[29, 0], &known).is_err());
        assert_eq!(check_engine(svc::ROOMTYPE, &[28, 0], &known), Ok(()));
        // `svc_stufftext` and the like are not for plugins.
        for number in 0..=255 {
            let ours = [svc::ROOMTYPE, svc::WEAPONANIM].contains(&number);
            assert_eq!(check_engine(number, &[0, 0], &known).is_ok(), ours);
        }
    }
}
