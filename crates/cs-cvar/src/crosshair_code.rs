//! The settings of the custom crosshair and the codes that carry them. [`Crosshair::decode`] takes
//! the codes of this game (`CS16-...`), of CS:GO and CS2 until September 2026 (`CSGO-...`) and of
//! CS2 since then (`CS` and 44 signs).
//!
//! A code of this game is a number of base 57, the lowest digit first. Its bytes are a CRC-16 of
//! the rest, the version, and bits: for each of [`SETTINGS`] a 0 if it has its standard value, else
//! a 1 and the value. Zeros at the end are left out, so that settings a later version adds at the
//! end of the list have their standard value in an older code.

mod valve;

use crate::CVarRegistry;

const ALPHABET: &[u8; 57] = b"ABCDEFGHJKLMNOPQRSTUVWXYZabcdefhijkmnopqrstuvwxyz23456789";
const PREFIX: &str = "CS16-";
const VERSION: u8 = 1;
/// CRC and version.
const HEAD: usize = 3;
/// No code of this game has more signs; every setting at its limit needs less.
const MAX_SIGNS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeError {
    /// Of no form a code has, or with a sign no code has.
    Form,
    /// The sum in the code does not fit the rest: mistyped, or the code of a match.
    Checksum,
    /// Of a version that came later than this game.
    Version,
    /// Codes of CS:GO have no such style.
    Style,
}

impl CodeError {
    pub fn text(self) -> &'static str {
        match self {
            Self::Form => "Not a crosshair code: they begin with CS16-, CSGO- or CS",
            Self::Checksum => "The checksum is wrong, a character may be mistyped",
            Self::Version => "This code was made by a newer version of the game",
            Self::Style => "The codes of CS:GO do not know this style",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flag,
    /// Anything outside of the range is the standard value.
    Choice,
    /// Counted in this part of a unit.
    Number(u32),
}

/// A cvar of the custom crosshair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub cvar: &'static str,
    kind: Kind,
    pub min: f64,
    pub max: f64,
    /// For the codes, whatever becomes of the default of the cvar.
    standard: f64,
}

const fn flag(cvar: &'static str, standard: f64) -> Setting {
    setting(cvar, Kind::Flag, 0.0, 1.0, standard)
}

const fn choice(cvar: &'static str, max: f64, standard: f64) -> Setting {
    setting(cvar, Kind::Choice, 0.0, max, standard)
}

const fn whole(cvar: &'static str, max: f64, standard: f64) -> Setting {
    setting(cvar, Kind::Number(1), 0.0, max, standard)
}

const fn hundredths(cvar: &'static str, min: f64, max: f64, standard: f64) -> Setting {
    setting(cvar, Kind::Number(100), min, max, standard)
}

const fn setting(cvar: &'static str, kind: Kind, min: f64, max: f64, standard: f64) -> Setting {
    Setting {
        cvar,
        kind,
        min,
        max,
        standard,
    }
}

/// Everything about the custom crosshair. The order and the ranges are part of the codes: a new
/// setting goes to the end and needs a new [`VERSION`].
pub const SETTINGS: [Setting; 26] = [
    choice("cl_crosshairstyle", 9.0, 4.0),
    hundredths("cl_crosshairsize", 0.0, 480.0, 5.0),
    hundredths("cl_crosshairthickness", 0.0, 480.0, 0.5),
    hundredths("cl_crosshairgap", -3840.0, 3840.0, 1.0),
    whole("cl_crosshair_screen_height", 65535.0, 0.0),
    flag("cl_crosshairgap_useweaponvalue", 0.0),
    flag("cl_crosshairdot", 0.0),
    flag("cl_crosshair_t", 0.0),
    choice("cl_crosshair_drawoutline", 2.0, 0.0),
    hundredths("cl_crosshair_outlinethickness", 0.0, 3.0, 1.0),
    whole("cl_crosshairoutline_r", 255.0, 0.0),
    whole("cl_crosshairoutline_g", 255.0, 0.0),
    whole("cl_crosshairoutline_b", 255.0, 0.0),
    whole("cl_crosshairoutline_a", 255.0, 255.0),
    choice("cl_crosshaircolor", 5.0, 1.0),
    whole("cl_crosshaircolor_r", 255.0, 50.0),
    whole("cl_crosshaircolor_g", 255.0, 250.0),
    whole("cl_crosshaircolor_b", 255.0, 50.0),
    flag("cl_crosshairusealpha", 1.0),
    whole("cl_crosshairalpha", 255.0, 200.0),
    whole("cl_crosshair_dynamic_splitdist", 127.0, 7.0),
    hundredths("cl_crosshair_dynamic_splitalpha_innermod", 0.0, 1.0, 1.0),
    hundredths("cl_crosshair_dynamic_splitalpha_outermod", 0.0, 1.0, 0.5),
    hundredths("cl_crosshair_dynamic_maxdist_splitratio", 0.0, 1.0, 0.3),
    whole("cl_crosshair_dynamic_spread_limit", 255.0, 255.0),
    whole("cl_crosshair_sniper_width", 20.0, 1.0),
];

impl Setting {
    fn parts(&self) -> f64 {
        match self.kind {
            Kind::Number(parts) => f64::from(parts),
            Kind::Flag | Kind::Choice => 1.0,
        }
    }

    fn bits(&self) -> u32 {
        u32::BITS - self.steps(self.max).leading_zeros()
    }

    /// How a value is kept: the steps from the lowest one.
    fn steps(&self, value: f64) -> u32 {
        let value = match self.kind {
            Kind::Choice if !(self.min..=self.max).contains(&value) => self.standard,
            _ => value.clamp(self.min, self.max),
        };
        ((value - self.min) * self.parts()).round() as u32
    }

    fn value(&self, steps: u32) -> f64 {
        (f64::from(steps) + (self.min * self.parts()).round()) / self.parts()
    }
}

fn checksum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte) << 8, |crc, _| {
            crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    })
}

/// The signs of a number, the lowest digit first.
fn signs(bytes: &[u8], count: usize) -> String {
    let mut bytes = bytes.to_vec();
    let digits = (0..count).map(|_| {
        let mut rest = 0;
        for byte in &mut bytes {
            rest = rest << 8 | usize::from(*byte);
            *byte = (rest / ALPHABET.len()) as u8;
            rest %= ALPHABET.len();
        }
        char::from(ALPHABET[rest])
    });
    digits.collect()
}

/// The number of signs as `count` bytes.
fn number(signs: &str, count: usize) -> Result<Vec<u8>, CodeError> {
    let mut bytes = vec![0u8; count];
    for sign in signs.bytes().rev() {
        let digit = ALPHABET.iter().position(|a| *a == sign);
        let mut carry = digit.ok_or(CodeError::Form)?;
        for byte in bytes.iter_mut().rev() {
            carry += usize::from(*byte) * ALPHABET.len();
            *byte = (carry & 0xFF) as u8;
            carry >>= 8;
        }
        if carry != 0 {
            return Err(CodeError::Form);
        }
    }
    Ok(bytes)
}

/// The signs that so many bytes need.
fn sign_count(bytes: usize) -> usize {
    (bytes as f64 * 8.0 / (ALPHABET.len() as f64).log2()).ceil() as usize
}

/// A crosshair: the steps of each of [`SETTINGS`], or none for what a code does not tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crosshair([Option<u32>; SETTINGS.len()]);

impl Crosshair {
    pub fn from_cvars(cvars: &CVarRegistry) -> Self {
        Self(SETTINGS.map(|s| {
            Some(s.steps(match s.kind {
                Kind::Flag => f64::from(u8::from(cvars.get_bool(s.cvar))),
                _ => f64::from(cvars.get_f32(s.cvar)),
            }))
        }))
    }

    pub fn decode(code: &str) -> Result<Self, CodeError> {
        let code = code.trim();
        let Some(signs) = code.strip_prefix(PREFIX) else {
            return valve::decode(code);
        };
        let count = (HEAD..=signs.len().min(MAX_SIGNS))
            .find(|n| sign_count(*n) == signs.len())
            .ok_or(CodeError::Form)?;
        let bytes = number(signs, count)?;
        if checksum(&bytes[2..]).to_be_bytes() != bytes[..2] {
            return Err(CodeError::Checksum);
        }
        if bytes[2] != VERSION {
            return Err(CodeError::Version);
        }
        let payload = &bytes[HEAD..];
        let mut at = 0;
        let mut take = |count: u32| {
            (0..count).fold(0u32, |value, _| {
                let byte = payload.get(at / 8).copied().unwrap_or(0);
                let bit = byte >> (7 - at % 8) & 1;
                at += 1;
                value << 1 | u32::from(bit)
            })
        };
        Ok(Self(SETTINGS.map(|s| {
            Some(if take(1) == 1 {
                take(s.bits()).min(s.steps(s.max))
            } else {
                s.steps(s.standard)
            })
        })))
    }

    pub fn encode(&self) -> String {
        let mut bits = Vec::new();
        for (setting, steps) in SETTINGS.iter().zip(self.0) {
            let steps = steps.filter(|s| *s != setting.steps(setting.standard));
            bits.push(steps.is_some());
            if let Some(steps) = steps {
                bits.extend((0..setting.bits()).rev().map(|bit| steps >> bit & 1 != 0));
            }
        }
        let used = bits.iter().rposition(|bit| *bit).map_or(0, |last| last + 1);
        let mut bytes = vec![0, 0, VERSION];
        bytes.extend(bits[..used].chunks(8).map(|bits| {
            let set = bits.iter().enumerate().filter(|(_, bit)| **bit);
            set.fold(0, |byte, (i, _)| byte | 0x80u8 >> i)
        }));
        let sum = checksum(&bytes[2..]).to_be_bytes();
        bytes[..2].copy_from_slice(&sum);
        format!("{PREFIX}{}", signs(&bytes, sign_count(bytes.len())))
    }

    /// The code of CS:GO, which has no place for everything. Sizes in pixels become those of
    /// CS:GO on a screen of their height.
    pub fn encode_csgo(&self) -> Result<String, CodeError> {
        valve::encode(self)
    }

    /// Sets the cvars and turns the custom crosshair on.
    pub fn apply(&self, cvars: &mut CVarRegistry) {
        for (setting, steps) in SETTINGS.iter().zip(self.0) {
            if let Some(steps) = steps {
                cvars.set(setting.cvar, setting.value(steps).to_string());
            }
        }
        cvars.set("cl_crosshair_custom", "1");
    }

    /// The value of one of [`SETTINGS`].
    pub fn get(&self, cvar: &str) -> f32 {
        let found = SETTINGS.iter().zip(self.0).find(|(s, _)| s.cvar == cvar);
        debug_assert!(found.is_some(), "{cvar}");
        found.map_or(0.0, |(setting, steps)| {
            steps.map_or(setting.standard, |steps| setting.value(steps)) as f32
        })
    }

    pub fn on(&self, cvar: &str) -> bool {
        self.get(cvar) != 0.0
    }

    fn put(&mut self, cvar: &str, value: f64) {
        let at = SETTINGS.iter().position(|s| s.cvar == cvar);
        debug_assert!(at.is_some(), "{cvar}");
        if let Some(at) = at {
            self.0[at] = Some(SETTINGS[at].steps(value));
        }
    }

    /// The pixels of the crosshair on a screen `height` high.
    pub fn sizes(&self, height: f32) -> Sizes {
        let [size, thickness, gap] = [
            "cl_crosshairsize",
            "cl_crosshairthickness",
            "cl_crosshairgap",
        ]
        .map(|name| self.get(name));
        let made_for = self.get("cl_crosshair_screen_height");
        if made_for > 0.0 {
            let scale = height / made_for.max(MIN_HEIGHT);
            // Nothing that is there gets lost on a small screen.
            let pixels = |v: f32| {
                if v > 0.0 {
                    (v * scale).round().max(1.0)
                } else {
                    0.0
                }
            };
            Sizes {
                in_pixels: true,
                scale,
                length: pixels(size),
                thickness: pixels(thickness),
                distance: pixels(gap),
            }
        } else {
            let scale = height / UNITS;
            let pixels = |v: f32| (v * scale).round_ties_even();
            let thickness = pixels(thickness).max(1.0);
            Sizes {
                in_pixels: false,
                scale,
                length: pixels(size),
                thickness,
                distance: (BASE_GAP + gap).trunc() + (thickness * 0.5).ceil(),
            }
        }
    }

    /// The same crosshair on a screen `height` high, with its sizes counted the other way.
    pub fn recounted(&self, in_pixels: bool, height: f32) -> Self {
        let now = self.sizes(height);
        let mut out = *self;
        if now.in_pixels == in_pixels {
            return out;
        }
        let values = if in_pixels {
            [now.length, now.thickness, now.distance.max(0.0), height]
        } else {
            let units = UNITS / height;
            let gap = now.distance - (now.thickness * 0.5).ceil() - BASE_GAP;
            [now.length * units, now.thickness * units, gap, 0.0]
        };
        for (cvar, value) in [
            "cl_crosshairsize",
            "cl_crosshairthickness",
            "cl_crosshairgap",
            "cl_crosshair_screen_height",
        ]
        .into_iter()
        .zip(values)
        {
            out.put(cvar, value.into());
        }
        out
    }
}

/// The screen height the sizes of CS:GO count in.
const UNITS: f32 = 480.0;
/// The clear space beside the square in the middle at `cl_crosshairgap 0`, in pixels of any screen.
pub const BASE_GAP: f32 = 4.0;
/// CS2 takes no lower `cl_crosshair_screen_height`.
const MIN_HEIGHT: f32 = 240.0;

/// The measures of a crosshair in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizes {
    /// Counted like CS2 since September 2026.
    pub in_pixels: bool,
    /// Pixels in one of the units the sizes count in.
    pub scale: f32,
    pub length: f32,
    pub thickness: f32,
    /// From the middle to the lines.
    pub distance: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard() -> Crosshair {
        Crosshair(SETTINGS.map(|s| Some(s.steps(s.standard))))
    }

    #[test]
    fn the_standard_crosshair_is_the_one_of_the_cvars() {
        let cvars = CVarRegistry::new_with_defaults();
        for s in SETTINGS {
            assert!(cvars.get(s.cvar).is_some(), "{}", s.cvar);
        }
        assert_eq!(Crosshair::from_cvars(&cvars), standard());
        assert_eq!(standard().encode().len(), PREFIX.len() + sign_count(HEAD));
    }

    #[test]
    fn a_code_brings_back_every_setting() {
        let mut lowest = CVarRegistry::new_with_defaults();
        let mut highest = CVarRegistry::new_with_defaults();
        for s in SETTINGS {
            let between = s.value(s.steps(s.max) / 3);
            for value in [s.min, between, s.max] {
                let mut from = CVarRegistry::new_with_defaults();
                from.set(s.cvar, value.to_string());
                let code = Crosshair::from_cvars(&from).encode();
                let mut to = CVarRegistry::new_with_defaults();
                Crosshair::decode(&code).unwrap().apply(&mut to);
                for other in SETTINGS {
                    let (a, b) = (from.get_str(other.cvar), to.get_str(other.cvar));
                    assert_eq!(a, b, "{} {value}: {code}", other.cvar);
                }
                assert!(to.get_bool("cl_crosshair_custom"));
            }
            lowest.set(s.cvar, s.min.to_string());
            highest.set(s.cvar, s.max.to_string());
        }
        for cvars in [lowest, highest] {
            let crosshair = Crosshair::from_cvars(&cvars);
            let code = crosshair.encode();
            assert!(code.len() <= 60, "{code}");
            assert_eq!(Crosshair::decode(&code), Ok(crosshair));
        }
    }

    #[test]
    fn values_out_of_range_are_kept_as_they_are_drawn() {
        let mut cvars = CVarRegistry::new_with_defaults();
        for (name, value, kept) in [
            ("cl_crosshairstyle", "77", 4.0),
            ("cl_crosshaircolor", "-1", 1.0),
            ("cl_crosshairsize", "9999", 480.0),
            ("cl_crosshairdot", "5", 1.0),
            ("cl_crosshairthickness", "0.333", 0.33),
        ] {
            cvars.set(name, value);
            let crosshair = Crosshair::from_cvars(&cvars);
            assert_eq!(crosshair.get(name), kept, "{name}");
            assert_eq!(Crosshair::decode(&crosshair.encode()), Ok(crosshair));
        }
    }

    /// Codes in the wild must keep their meaning.
    #[test]
    fn the_first_version_stays_what_it_is() {
        let mut crosshair = standard();
        assert_eq!(crosshair.encode(), "CS16-dridB");
        for (cvar, value) in [
            ("cl_crosshairsize", 2.0),
            ("cl_crosshairthickness", 1.0),
            ("cl_crosshairgap", -2.0),
            ("cl_crosshair_drawoutline", 1.0),
            ("cl_crosshairusealpha", 0.0),
            ("cl_crosshair_sniper_width", 3.0),
        ] {
            crosshair.put(cvar, value);
        }
        assert_eq!(crosshair.encode(), "CS16-pWYhOPSAA8es3YN5JVdB");
        assert_eq!(
            Crosshair::decode("CS16-pWYhOPSAA8es3YN5JVdB"),
            Ok(crosshair)
        );
    }

    #[test]
    fn a_mistyped_code_is_refused_and_changes_nothing() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("cl_crosshairsize", "2.5");
        cvars.set("cl_crosshairgap", "-3");
        let good = Crosshair::from_cvars(&cvars).encode();
        for at in PREFIX.len()..good.len() {
            for sign in ALPHABET {
                let mut code = good.clone().into_bytes();
                code[at] = *sign;
                let code = String::from_utf8(code).unwrap();
                assert_eq!(Crosshair::decode(&code).is_ok(), code == good, "{code}");
            }
        }
        for code in [
            "",
            "CS16",
            "CS16-",
            "CS16-A",
            "cs16-AAAAA",
            "CS16-0OIl1",
            &good[..good.len() - 1],
            &format!("{good}A"),
            &format!("CS16-{}", "9".repeat(500)),
            "CS\u{448}",
        ] {
            assert!(Crosshair::decode(code).is_err(), "{code}");
        }
        assert_eq!(
            Crosshair::decode(&format!(" {good}\n")).unwrap().encode(),
            good
        );

        let mut later = vec![0, 0, VERSION + 1, 0x80];
        let sum = checksum(&later[2..]).to_be_bytes();
        later[..2].copy_from_slice(&sum);
        let later = format!("CS16-{}", signs(&later, sign_count(later.len())));
        assert_eq!(Crosshair::decode(&later), Err(CodeError::Version));
        for code in [&later, "CS16-AAAAA", "nonsense"] {
            let before = Crosshair::from_cvars(&cvars);
            cvars.execute_script(&format!("apply_crosshair_code {code}"));
            assert_eq!(Crosshair::from_cvars(&cvars), before);
            assert!(!cvars.get_bool("cl_crosshair_custom"));
        }
    }

    #[test]
    fn counted_the_other_way_a_crosshair_keeps_its_pixels() {
        for height in [600.0, 800.0, 1080.0, 1440.0] {
            for (size, thickness, gap) in [(5.0, 0.5, 1.0), (2.0, 1.0, -2.0), (9.3, 2.4, 3.0)] {
                let mut units = standard();
                units.put("cl_crosshairsize", size);
                units.put("cl_crosshairthickness", thickness);
                units.put("cl_crosshairgap", gap);
                let pixels = units.recounted(true, height);
                let back = pixels.recounted(false, height);
                let (a, b, c) = (
                    units.sizes(height),
                    pixels.sizes(height),
                    back.sizes(height),
                );
                assert_eq!((b.length, b.thickness), (a.length, a.thickness));
                assert_eq!(b.distance, a.distance);
                assert_eq!(c, a);
                assert_eq!(pixels.recounted(true, height), pixels);
            }
        }
    }
}
