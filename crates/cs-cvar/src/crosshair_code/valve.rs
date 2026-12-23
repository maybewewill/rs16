//! The codes of Valve's games. Byte 0 is the sum of the others, byte 1 the version.
//!
//! `CSGO-xxxxx-xxxxx-xxxxx-xxxxx-xxxxx` has 18 bytes. Version 1 is that of CS:GO and of CS2 until
//! September 2026, versions 3 and 4 count in pixels and were in use for a week. Since then CS2
//! writes `CS` and 44 signs, 32 bytes, that begin with version 1 again.

use super::{CodeError, Crosshair, MIN_HEIGHT, SETTINGS, number, signs};

const OLD_PREFIX: &str = "CSGO-";
const OLD_BYTES: usize = 18;
const GROUPS: usize = 5;
const GROUP_LEN: usize = 5;
const NEW_PREFIX: &str = "CS";
const NEW_BYTES: usize = 32;
const NEW_SIGNS: usize = 44;
/// No crosshair opens so far: the lines of `cl_crosshairstyle 2` stay whole.
const NEVER_SPLIT: f64 = 127.0;

fn checksum(bytes: &[u8]) -> u8 {
    bytes[1..].iter().fold(0, |sum, b| sum.wrapping_add(*b))
}

fn bit(byte: u8, n: u8) -> f64 {
    f64::from(byte >> n & 1)
}

pub(super) fn decode(code: &str) -> Result<Crosshair, CodeError> {
    let old = code.strip_prefix(OLD_PREFIX);
    let bytes = if let Some(rest) = old {
        let groups: Vec<&str> = rest.split('-').collect();
        if groups.len() != GROUPS || groups.iter().any(|g| g.len() != GROUP_LEN) {
            return Err(CodeError::Form);
        }
        number(&groups.concat(), OLD_BYTES)?
    } else {
        let rest = code.strip_prefix(NEW_PREFIX).unwrap_or_default();
        if rest.len() != NEW_SIGNS {
            return Err(CodeError::Form);
        }
        number(rest, NEW_BYTES)?
    };
    if bytes[0] != checksum(&bytes) {
        return Err(CodeError::Checksum);
    }
    match (old.is_some(), bytes[1]) {
        (true, 1) => Ok(in_units(&bytes)),
        (true, 3 | 4) => pixels_of_september(&bytes),
        (false, 1) => pixels(&bytes),
        _ => Err(CodeError::Version),
    }
}

fn in_units(b: &[u8]) -> Crosshair {
    let mut out = Crosshair([None; SETTINGS.len()]);
    let tenths = |v: u8| f64::from(v) / 10.0;
    // Styles 0 and 3 open without a split, 1 does not open.
    let style = b[13] >> 1 & 7;
    let split = if matches!(style, 0 | 3) {
        NEVER_SPLIT
    } else {
        f64::from(b[8] & 0x7F)
    };
    let size = u16::from_le_bytes([b[14], b[15]]) & 0x1FFF;
    for (cvar, value) in [
        (
            "cl_crosshairstyle",
            match style {
                0 | 2 | 3 => 2.0,
                5 => 5.0,
                _ => 4.0,
            },
        ),
        ("cl_crosshairsize", f64::from(size) / 10.0),
        ("cl_crosshairthickness", tenths(b[12])),
        ("cl_crosshairgap", f64::from(b[2] as i8) / 10.0),
        ("cl_crosshair_screen_height", 0.0),
        ("cl_crosshairgap_useweaponvalue", bit(b[13], 5)),
        ("cl_crosshairdot", bit(b[13], 4)),
        ("cl_crosshair_t", bit(b[13], 7)),
        ("cl_crosshair_drawoutline", bit(b[10], 3)),
        ("cl_crosshair_outlinethickness", f64::from(b[3]) / 2.0),
        ("cl_crosshairoutline_r", 0.0),
        ("cl_crosshairoutline_g", 0.0),
        ("cl_crosshairoutline_b", 0.0),
        ("cl_crosshairoutline_a", 255.0),
        ("cl_crosshaircolor", f64::from(b[10] & 7)),
        ("cl_crosshaircolor_r", b[4].into()),
        ("cl_crosshaircolor_g", b[5].into()),
        ("cl_crosshaircolor_b", b[6].into()),
        ("cl_crosshairusealpha", bit(b[13], 6)),
        ("cl_crosshairalpha", b[7].into()),
        ("cl_crosshair_dynamic_splitdist", split),
        (
            "cl_crosshair_dynamic_splitalpha_innermod",
            tenths(b[10] >> 4),
        ),
        (
            "cl_crosshair_dynamic_splitalpha_outermod",
            tenths(b[11] & 0xF),
        ),
        (
            "cl_crosshair_dynamic_maxdist_splitratio",
            tenths(b[11] >> 4),
        ),
    ] {
        out.put(cvar, value);
    }
    out
}

/// Versions 3 and 4 as CS2 turns them into its newer code.
fn pixels_of_september(b: &[u8]) -> Result<Crosshair, CodeError> {
    let bits = u32::from_le_bytes([b[10], b[11], b[12], b[13]]);
    let outline = if b[1] == 3 {
        b[2] >> 5 & 1
    } else {
        b[13] >> 4 & 3
    };
    let inner = (bits >> 7 & 0x1F) * 5;
    let outer = (bits >> 12 & 0xF) * 5;
    let split = bits & 0x7F | inner << 7 | outer << 14 | (bits >> 16 & 0x7F) << 21;
    let thickness = (bits >> 23 & 0x1F) as u8;
    let mut new = [0; NEW_BYTES];
    new[2..4].copy_from_slice(&b[14..16]);
    new[4] = b[2] & 0xCF;
    new[5..9].copy_from_slice(&b[3..7]);
    // Black, as strong as the lines.
    new[12] = b[6];
    new[13] = outline << 6 | thickness;
    new[14] = b[7];
    new[16] = b[8];
    new[17] = b[9];
    new[18..22].copy_from_slice(&split.to_le_bytes());
    pixels(&new)
}

/// What is about the aiming points of scopes and the recoil has no use here: the scopes of this
/// game have no such point, and its view goes with the recoil.
fn pixels(b: &[u8]) -> Result<Crosshair, CodeError> {
    let height = u16::from_le_bytes([b[2], b[3]]);
    if height == 0 {
        return Err(CodeError::Form);
    }
    let bits = u32::from_le_bytes([b[18], b[19], b[20], b[21]]);
    let share = |from: u32| f64::from((bits >> from & 0x7F).min(100)) / 100.0;
    let thickness = b[13] & 0x3F;
    let mut out = Crosshair([None; SETTINGS.len()]);
    for (cvar, value) in [
        ("cl_crosshairstyle", f64::from((b[4] & 0x1F).min(9))),
        ("cl_crosshairsize", b[16].into()),
        ("cl_crosshairthickness", thickness.min(32).into()),
        ("cl_crosshairgap", i16::from_le_bytes([b[14], b[15]]).into()),
        (
            "cl_crosshair_screen_height",
            f64::from(height).max(MIN_HEIGHT.into()),
        ),
        ("cl_crosshairgap_useweaponvalue", 0.0),
        ("cl_crosshairdot", bit(b[4], 6)),
        ("cl_crosshair_t", bit(b[4], 7)),
        ("cl_crosshair_drawoutline", f64::from((b[13] >> 6).min(2))),
        ("cl_crosshair_outlinethickness", 1.0),
        ("cl_crosshairoutline_r", b[9].into()),
        ("cl_crosshairoutline_g", b[10].into()),
        ("cl_crosshairoutline_b", b[11].into()),
        ("cl_crosshairoutline_a", b[12].into()),
        ("cl_crosshaircolor", 5.0),
        ("cl_crosshaircolor_r", b[5].into()),
        ("cl_crosshaircolor_g", b[6].into()),
        ("cl_crosshaircolor_b", b[7].into()),
        ("cl_crosshairusealpha", 1.0),
        ("cl_crosshairalpha", b[8].into()),
        ("cl_crosshair_dynamic_splitdist", f64::from(bits & 0x7F)),
        ("cl_crosshair_dynamic_splitalpha_innermod", share(7)),
        (
            "cl_crosshair_dynamic_splitalpha_outermod",
            (share(14) + 0.3).min(1.0),
        ),
        ("cl_crosshair_dynamic_maxdist_splitratio", share(21)),
        ("cl_crosshair_dynamic_spread_limit", b[17].into()),
    ] {
        out.put(cvar, value);
    }
    Ok(out)
}

/// Version 1.
pub(super) fn encode(crosshair: &Crosshair) -> Result<String, CodeError> {
    let made_for = crosshair.get("cl_crosshair_screen_height");
    let crosshair = crosshair.recounted(false, made_for.max(MIN_HEIGHT));
    let of = |name: &str| crosshair.get(name);
    let tenths = |name: &str, max: f32| (of(name) * 10.0).round().clamp(0.0, max) as u16;
    let bit = |name: &str, n: u8| u8::from(crosshair.on(name)) << n;
    let byte = |name: &str| of(name) as u8;
    let split = byte("cl_crosshair_dynamic_splitdist");
    let whole = f64::from(split) == NEVER_SPLIT;
    let (style, dot_only) = match byte("cl_crosshairstyle") {
        2 if whole => (3, false),
        0 => (3, false),
        style @ (2 | 4 | 5) => (style, false),
        6 => (4, true),
        _ => return Err(CodeError::Style),
    };
    let size = if dot_only {
        0
    } else {
        tenths("cl_crosshairsize", f32::from(0x1FFFu16))
    };
    let outline = match byte("cl_crosshair_drawoutline") {
        // Half an outline is the thin one.
        2 => 1,
        _ => (of("cl_crosshair_outlinethickness") * 2.0).round() as u8,
    };
    let gap = (of("cl_crosshairgap") * 10.0).round().clamp(-128.0, 127.0) as i8;
    let mut bytes = [0u8; OLD_BYTES];
    bytes[1] = 1;
    bytes[2] = gap as u8;
    bytes[3] = outline;
    bytes[4] = byte("cl_crosshaircolor_r");
    bytes[5] = byte("cl_crosshaircolor_g");
    bytes[6] = byte("cl_crosshaircolor_b");
    bytes[7] = byte("cl_crosshairalpha");
    bytes[8] = if whole { 7 } else { split };
    // `cl_fixedcrosshairgap 3`, the default.
    bytes[9] = 30;
    bytes[10] = byte("cl_crosshaircolor")
        | bit("cl_crosshair_drawoutline", 3)
        | (tenths("cl_crosshair_dynamic_splitalpha_innermod", 10.0) as u8) << 4;
    bytes[11] = tenths("cl_crosshair_dynamic_splitalpha_outermod", 10.0) as u8
        | (tenths("cl_crosshair_dynamic_maxdist_splitratio", 10.0) as u8) << 4;
    bytes[12] = tenths("cl_crosshairthickness", 255.0) as u8;
    bytes[13] = style << 1
        | bit("cl_crosshairdot", 4)
        | u8::from(dot_only) << 4
        | bit("cl_crosshairgap_useweaponvalue", 5)
        | bit("cl_crosshairusealpha", 6)
        | bit("cl_crosshair_t", 7);
    bytes[14..16].copy_from_slice(&size.to_le_bytes());
    bytes[0] = checksum(&bytes);
    let signs = signs(&bytes, GROUPS * GROUP_LEN);
    let groups: Vec<&str> = (0..GROUPS)
        .map(|i| &signs[i * GROUP_LEN..(i + 1) * GROUP_LEN])
        .collect();
    Ok(format!("{OLD_PREFIX}{}", groups.join("-")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CVarRegistry;

    /// The values of the cvars a code sets, in the order of `names`.
    fn values(code: &str, names: &str) -> String {
        let crosshair = Crosshair::decode(code).unwrap_or_else(|e| panic!("{code}: {e:?}"));
        let values = names.split_whitespace().map(|name| {
            let name = format!("cl_crosshair{name}");
            let at = SETTINGS.iter().position(|s| s.cvar == name).unwrap();
            let steps = crosshair.0[at].expect("told by the code");
            SETTINGS[at].value(steps).to_string()
        });
        values.collect::<Vec<_>>().join(" ")
    }

    /// Codes with the values of github.com/akiver/csgo-sharecode and SyberiaK/csxhair 1.0.1.
    #[test]
    fn known_codes_of_csgo() {
        let names = "style size thickness gap _screen_height gap_useweaponvalue dot _t \
            _drawoutline _outlinethickness color color_r color_g color_b usealpha alpha \
            _dynamic_splitdist _dynamic_splitalpha_innermod _dynamic_splitalpha_outermod \
            _dynamic_maxdist_splitratio";
        for (code, expected) in [
            (
                "CSGO-LibdP-VCVEd-ESayK-rSivi-2UBtG",
                "2 5 0.5 1 0 0 0 0 0 1 1 50 250 50 0 200 127 1 0.5 0.3",
            ),
            (
                "CSGO-Cn37R-YE7vo-pLCAL-aURmZ-z6zkG",
                "2 4.6 1.2 -1.3 0 1 1 1 1 2 5 175 81 213 1 137 6 0.6 0.4 0.5",
            ),
            (
                "CSGO-9JzcN-4dZtA-DdXis-8qz5T-rCnkP",
                "4 5 0.5 1 0 1 1 0 0 1 5 50 250 50 1 200 7 1 0.5 0.3",
            ),
            (
                "CSGO-fCUBz-CBHss-a74RP-SEdO8-mvZpG",
                "2 5 0.5 1 0 1 1 0 0 1 5 50 250 50 1 200 7 1 0.5 0.3",
            ),
            (
                "CSGO-WsnnD-eHaMw-QNDf9-oxuDh-ydOUD",
                "2 10 0.6 -2.2 0 1 0 0 1 1 1 50 250 50 1 200 3 0 1 1",
            ),
            (
                "CSGO-ZrEjo-yASEP-OAdce-Sf44w-rhK5O",
                "2 7.2 1.5 -1.2 0 0 1 1 0 1 5 232 88 227 0 136 7 0.5 0.6 0.5",
            ),
        ] {
            assert_eq!(values(code, names), expected, "{code}");
            // The way back, without what has no cvar here.
            let crosshair = Crosshair::decode(code).unwrap();
            let again = crosshair.encode_csgo().unwrap();
            assert_eq!(values(&again, names), expected, "{again}");
        }
        // This one has nothing that gets lost.
        let code = "CSGO-LibdP-VCVEd-ESayK-rSivi-2UBtG";
        assert_eq!(
            Crosshair::decode(code).unwrap().encode_csgo().as_deref(),
            Ok(code)
        );
    }

    /// Codes CS2 wrote, with the settings it had: from akiver/csgo-sharecode (the first eight and
    /// one of its pull request 80) and from the configs of SyberiaK/csxhair 2.0.1.
    #[test]
    fn known_codes_in_pixels() {
        let names = "style size thickness gap _screen_height dot _t _drawoutline outline_r \
            outline_g outline_b outline_a color_r color_g color_b alpha _dynamic_splitdist \
            _dynamic_splitalpha_innermod _dynamic_splitalpha_outermod \
            _dynamic_maxdist_splitratio _dynamic_spread_limit";
        for (code, expected) in [
            (
                "CSGO-MnUCC-89iG7-2cVar-wy7Yn-amCpF",
                "6 8 3 4 1080 1 0 1 0 0 0 255 252 15 192 255 7 1 0.45 0.3 255",
            ),
            (
                "CSGO-tsJdC-2PFX6-fw8qD-6GDaX-rYCUM",
                "4 0 3 0 768 1 0 0 0 0 0 255 0 40 255 255 4 1 0.3 0 181",
            ),
            (
                "CSGO-vcmKL-TWb8f-ddSDD-qM2Xx-T66VH",
                "4 4 5 0 1080 1 0 1 0 0 0 255 172 14 61 255 3 0 1 1 255",
            ),
            (
                "CSGO-cA4U9-hiJwT-Wo9NA-YmTS8-WfH4C",
                "6 2 2 2 960 0 0 1 0 0 0 255 0 255 14 255 6 1 0.4 0.3 227",
            ),
            (
                "CSGO-p4NqQ-mV2es-p2UF3-Q9HWe-fVmoE",
                "3 8 1 4 1080 0 0 1 0 0 0 255 0 255 0 255 7 1 0.45 0.3 255",
            ),
            (
                "CSGO-hLbCn-69VT6-Bok83-9MOqW-SWzwQ",
                "4 8 2 4 1080 0 0 0 0 0 0 255 50 250 50 255 7 1 0.4 0.3 255",
            ),
            (
                "CSGO-G8oAC-RyvWc-Hi3CZ-voSwn-QJbfE",
                "8 7 20 25 768 1 0 1 0 0 0 255 124 57 57 255 3 1 0.35 0 181",
            ),
            (
                "CSGO-sP6xU-TSyN9-sZcO5-2D48M-UppkP",
                "2 5 1 0 768 1 0 0 0 0 0 255 255 0 0 255 3 1 0.3 0 255",
            ),
            (
                "CSvbPubOq37zTGqtsPTP5QTrp5CB4xFXiKRLfzJsm49ZRe",
                "2 5 1 0 768 1 0 0 0 0 0 255 255 0 0 255 3 1 0.35 0 181",
            ),
            (
                "CSHt3ObzKS3ikGJLRBVrKjPUrhOCikyke53na8cJFtNZKa",
                "2 5 1 0 768 1 0 0 0 0 0 255 255 0 0 255 3 1 0.35 0 181",
            ),
            (
                "CSAB6Oby2JUDOrBRy4jRcsR6JOQdhbszKF9GuKQGhKVwAc",
                "9 255 12 -7 1440 0 1 2 40 50 60 128 10 20 30 200 127 0.29 0.97 0.63 64",
            ),
        ] {
            assert_eq!(values(code, names), expected, "{code}");
        }
        // These configs do not name the screen height.
        let names = "_drawoutline _dynamic_maxdist_splitratio _dynamic_splitalpha_innermod \
            _dynamic_splitalpha_outermod _dynamic_splitdist _dynamic_spread_limit gap size _t \
            thickness alpha color_b color_g color_r dot outline_a style";
        for (code, expected) in [
            (
                "CS2YzM7EJwGv3sYsU4qmobJcPLZhFjKhr5q4Wb99W5xkPG",
                "1 0.5 0 1 7 128 3 6 0 1 255 255 255 0 0 220 4",
            ),
            (
                "CS79byk66n3MDmLt7wsajyQYn6xmRCbYMQ2TTP2AJFPrGm",
                "1 0.4 0.2 0.8 6 96 2 7 0 1 255 50 255 50 0 200 4",
            ),
            (
                "CS8uxRudYMZOtXOsifOnWNQSaLPYfxec2bUk8Oap5bDVWM",
                "1 0.5 0 1 7 96 3 7 1 1 255 255 200 0 0 230 4",
            ),
            (
                "CStFaepr7crRZkpjS3ADOr47heA7AQZA2C9znRz2Q2ffSa",
                "2 0.5 0 1 7 128 3 8 0 1 255 255 255 255 0 255 4",
            ),
            (
                "CSuRy56Q5k5GLXdQBOKF5JJNL7a2qtnuBeJ3RGa26EkmWL",
                "2 0.5 0 1 7 64 1 3 0 1 255 0 0 255 1 255 4",
            ),
            (
                "CSxWdyKY3veecTUDcCujLE76VQpJDvE3YGbSDCyBSA4wYC",
                "2 0.8 0.15 0.95 3 255 -2 10 0 2 255 255 50 50 1 255 2",
            ),
        ] {
            assert_eq!(values(code, names), expected, "{code}");
        }
        let code = "CSjiGndQBvco46M6hcaQvNm9AWnCmfPqA2t9FBybqCsycS";
        assert_eq!(values(code, "gap _drawoutline"), "1 0");
    }

    #[test]
    fn bad_codes_say_why() {
        for code in [
            "",
            "CSGO",
            "hello",
            "CSGO-LibdP-VCVEd-ESayK-rSivi",
            "CSGO-LibdP-VCVEd-ESayK-rSivi-2UBtG-AAAAA",
            // 0, 1, I, g and l are in no code.
            "CSGO-11111-22222-33333-44444-55555",
            "CSGO-LibdP-VCVEd-ESayK-rSivi-2UBé",
            // More than 18 and 32 bytes.
            "CSGO-99999-99999-99999-99999-99999",
            "CS99999999999999999999999999999999999999999999",
            "CSvbPubOq37zTGqtsPTP5QTrp5CB4xFXiKRLfzJsm49ZR",
            // Without a screen height.
            "CSAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            let error = Crosshair::decode(code).unwrap_err();
            let empty = code.ends_with("AAAAAAAA");
            let expected = if empty {
                CodeError::Version
            } else {
                CodeError::Form
            };
            assert_eq!(error, expected, "{code}");
        }
        for code in [
            "CSGO-LibdP-VCVEd-ESayK-rSivi-2UBtF",
            "CSvbPubOq37zTGqtsPTP5QTrp5CB4xFXiKRLfzJsm49ZRf",
        ] {
            assert_eq!(Crosshair::decode(code), Err(CodeError::Checksum), "{code}");
        }
        for (len, prefix, version) in [(OLD_BYTES, "CSGO-", 5), (NEW_BYTES, "CS", 2)] {
            let mut bytes = vec![0; len];
            bytes[..2].copy_from_slice(&[version, version]);
            let code = if len == OLD_BYTES {
                let signs = signs(&bytes, 25);
                let groups: Vec<&str> = (0..5).map(|i| &signs[i * 5..i * 5 + 5]).collect();
                format!("{prefix}{}", groups.join("-"))
            } else {
                format!("{prefix}{}", signs(&bytes, NEW_SIGNS))
            };
            assert_eq!(Crosshair::decode(&code), Err(CodeError::Version), "{code}");
        }
        let mut bytes = [0; NEW_BYTES];
        bytes[..2].copy_from_slice(&[1, 1]);
        let code = format!("CS{}", signs(&bytes, NEW_SIGNS));
        assert_eq!(
            Crosshair::decode(&code),
            Err(CodeError::Form),
            "no screen height"
        );
    }

    #[test]
    fn pixels_go_into_a_code_of_csgo_as_well_as_they_can() {
        let code = "CSGO-hLbCn-69VT6-Bok83-9MOqW-SWzwQ";
        let crosshair = Crosshair::decode(code).unwrap();
        let old = Crosshair::decode(&crosshair.encode_csgo().unwrap()).unwrap();
        let (a, b) = (crosshair.sizes(1080.0), old.sizes(1080.0));
        assert_eq!(
            (a.length, a.thickness, a.distance),
            (b.length, b.thickness, b.distance)
        );
        let mut quad = crosshair;
        quad.put("cl_crosshairstyle", 9.0);
        assert_eq!(quad.encode_csgo(), Err(CodeError::Style));
    }

    #[test]
    fn the_console_takes_and_prints_codes() {
        let mut reg = CVarRegistry::new_with_defaults();
        let last = |reg: &CVarRegistry| reg.log_lines().back().unwrap().text.clone();
        reg.set("cl_crosshair_sniper_width", "2");
        for code in [
            "CSGO-Cn37R-YE7vo-pLCAL-aURmZ-z6zkG",
            "CSGO-G8oAC-RyvWc-Hi3CZ-voSwn-QJbfE",
            "CS2YzM7EJwGv3sYsU4qmobJcPLZhFjKhr5q4Wb99W5xkPG",
        ] {
            reg.set("cl_crosshair_custom", "0");
            let line = format!("apply_crosshair_code {code}");
            assert!(reg.execute_script(&line).is_empty());
            assert!(reg.get_bool("cl_crosshair_custom"), "{code}");
            // No code of Valve tells it.
            assert_eq!(reg.get_str("cl_crosshair_sniper_width"), "2");
            let now = Crosshair::from_cvars(&reg);
            reg.execute_script("print_crosshair_code");
            assert!(last(&reg).starts_with("CS16-"), "{}", last(&reg));
            assert_eq!(Crosshair::decode(&last(&reg)), Ok(now));
        }
        reg.execute_script("print_crosshair_code csgo");
        assert!(last(&reg).starts_with("CSGO-"), "{}", last(&reg));
        reg.set("cl_crosshairstyle", "8");
        reg.execute_script("print_crosshair_code csgo");
        assert_eq!(last(&reg), CodeError::Style.text());

        // A bad one changes nothing and says so.
        let values = |reg: &CVarRegistry| -> Vec<String> {
            reg.vars().values().map(|v| v.value.clone()).collect()
        };
        let before = values(&reg);
        for code in ["CSGO-nope", "CS16-nope", "nope"] {
            reg.execute_script(&format!("apply_crosshair_code {code}"));
            assert!(last(&reg).contains("CS16-") || last(&reg).contains("checksum"));
        }
        assert_eq!(before, values(&reg));
    }
}
