//! The colour of the HUD (`cl_hud_color`). The original draws it in amber.

use cs_cvar::CVarRegistry;
use egui::Color32;
use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};

/// The amber of the original (`RGB_YELLOWISH`).
pub const AMBER: Color32 = Color32::from_rgb(255, 160, 0);

/// The values 1 to 10 of `cl_hud_color`.
const PRESETS: [(&str, Color32); 10] = [
    ("White", Color32::from_rgb(255, 255, 255)),
    ("Light blue", Color32::from_rgb(140, 200, 255)),
    ("Blue", Color32::from_rgb(70, 130, 255)),
    ("Purple", Color32::from_rgb(180, 100, 255)),
    ("Red", Color32::from_rgb(255, 60, 60)),
    ("Orange", Color32::from_rgb(255, 110, 20)),
    ("Yellow", Color32::from_rgb(255, 230, 40)),
    ("Green", Color32::from_rgb(70, 230, 70)),
    ("Aqua", Color32::from_rgb(0, 230, 210)),
    ("Pink", Color32::from_rgb(255, 120, 190)),
];
const TEAM: i32 = PRESETS.len() as i32 + 1;
/// The value of `cl_hud_color` for the colour of [`OWN_CVARS`].
pub const OWN: i32 = TEAM + 1;
pub const OWN_CVARS: [&str; 3] = ["cl_hud_color_r", "cl_hud_color_g", "cl_hud_color_b"];

/// The names of the values of `cl_hud_color`, from 0.
pub fn names() -> impl Iterator<Item = &'static str> {
    let presets = PRESETS.iter().map(|(name, _)| *name);
    std::iter::once("Original")
        .chain(presets)
        .chain(["Color of the team", "Own color"])
}

/// What `cl_hud_color` says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HudColor {
    #[default]
    Original,
    Fixed(Color32),
    Team,
}

impl HudColor {
    pub fn from_cvars(cvars: &CVarRegistry) -> Self {
        match cvars.get_i32("cl_hud_color") {
            TEAM => Self::Team,
            OWN => Self::Fixed(own(cvars)),
            n => usize::try_from(n)
                .ok()
                .and_then(|n| PRESETS.get(n.checked_sub(1)?))
                .map_or(Self::Original, |(_, color)| Self::Fixed(*color)),
        }
    }

    /// The colour in the place of the amber for a player of `team`, `None` for that of the
    /// original.
    pub fn chosen(self, team: Option<&str>) -> Option<Color32> {
        match (self, team) {
            (Self::Fixed(color), _) => Some(color),
            (Self::Team, Some(team @ ("CT" | "TERRORIST"))) => Some(super::hud::team_color(team)),
            _ => None,
        }
    }
}

/// The colour of `cl_hud_color_r/g/b`.
pub fn own(cvars: &CVarRegistry) -> Color32 {
    let [r, g, b] = OWN_CVARS.map(|cvar| cvars.get_f32(cvar).round().clamp(0.0, 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

/// The colours of a panel on a dark ground in the place of the amber ones of `ClientScheme.res`.
/// They are bright enough to read in every colour.
#[derive(Debug, Clone, Copy)]
pub struct Shades {
    pub text: Color32,
    pub dim: Color32,
    pub disabled: Color32,
}

impl Shades {
    pub fn of(color: Color32) -> Self {
        let own = luminance(color);
        let text = if own < 0.3 { lit(color, 0.3) } else { color };
        // The amber text of the scheme has 2.3 times the light of its dim text and 14 times that
        // of its disabled text.
        let light = own.max(0.3);
        Self {
            text,
            dim: lit(text, (light * 0.43).max(0.175)),
            disabled: lit(text, (light * 0.074).max(0.05)),
        }
    }
}

/// `color` as opaque as `original`.
pub fn as_opaque_as(original: Color32, color: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), original.a())
}

fn linear(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(linear_f32_from_gamma_u8)
}

fn light_of([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The relative luminance, 0 to 1.
pub(crate) fn luminance(color: Color32) -> f32 {
    light_of(linear(color))
}

/// `color` with the luminance `wanted`. One that cannot get so bright becomes paler.
fn lit(color: Color32, wanted: f32) -> Color32 {
    let rgb = linear(color);
    let most = rgb.into_iter().fold(0.0, f32::max);
    let full = if most > 0.0 {
        rgb.map(|v| v / most)
    } else {
        [1.0; 3]
    };
    let light = light_of(full);
    let rgb = if wanted <= light {
        full.map(|v| v * wanted / light)
    } else {
        let white = (wanted - light) / (1.0 - light);
        full.map(|v| v + (1.0 - v) * white)
    };
    let [r, g, b] = rgb.map(gamma_u8_from_linear_f32);
    Color32::from_rgb(r, g, b)
}

/// Hue, saturation and brightness of a colour, each 0 to 1.
pub fn hsv_of(color: Color32) -> [f32; 3] {
    let [r, g, b] = [color.r(), color.g(), color.b()].map(|v| f32::from(v) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    if range == 0.0 {
        return [0.0, 0.0, most];
    }
    let hue = if most == r {
        (g - b) / range
    } else if most == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    [(hue / 6.0).rem_euclid(1.0), range / most, most]
}

pub fn from_hsv([hue, saturation, brightness]: [f32; 3]) -> Color32 {
    let part = |shift: f32| {
        let at = (hue + shift).rem_euclid(1.0) * 6.0;
        let pure = ((at - 3.0).abs() - 1.0).clamp(0.0, 1.0);
        let v = brightness * (1.0 - saturation * (1.0 - pure));
        (v * 255.0).round() as u8
    };
    Color32::from_rgb(part(0.0), part(2.0 / 3.0), part(1.0 / 3.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_is_no_colour_is_the_original_one() {
        let mut cvars = CVarRegistry::new_with_defaults();
        assert_eq!(HudColor::from_cvars(&cvars), HudColor::Original);
        assert_eq!(own(&cvars), AMBER);
        for value in ["-1", "13", "99999999999", "-2147483648", "red", ""] {
            cvars.set("cl_hud_color", value);
            assert_eq!(HudColor::from_cvars(&cvars), HudColor::Original, "{value}");
        }
        let mut seen = vec![AMBER];
        for value in 1..=PRESETS.len() {
            cvars.set("cl_hud_color", value.to_string());
            let color = HudColor::from_cvars(&cvars).chosen(None).expect("a preset");
            assert!(!seen.contains(&color), "{value}");
            seen.push(color);
        }
        assert_eq!(names().count() as i32, OWN + 1);
    }

    #[test]
    fn the_team_and_the_own_colour() {
        let mut cvars = CVarRegistry::new_with_defaults();
        cvars.set("cl_hud_color", "11");
        let color = HudColor::from_cvars(&cvars);
        assert_eq!(
            color.chosen(Some("CT")),
            Some(Color32::from_rgb(153, 204, 255))
        );
        assert_eq!(
            color.chosen(Some("TERRORIST")),
            Some(Color32::from_rgb(255, 64, 64))
        );
        assert_eq!(color.chosen(Some("SPECTATOR")), None);
        assert_eq!(color.chosen(None), None);

        cvars.set("cl_hud_color", "12");
        for (cvar, value) in OWN_CVARS.into_iter().zip(["-5", "300", "12.6"]) {
            cvars.set(cvar, value);
        }
        let own = Color32::from_rgb(0, 255, 13);
        assert_eq!(HudColor::from_cvars(&cvars).chosen(None), Some(own));
    }

    /// The contrast of WCAG, on a black ground unless one is given.
    fn contrast(color: Color32, ground: Color32) -> f32 {
        let [a, b] = [luminance(color), luminance(ground)].map(|v| v + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_colour_can_be_read_on_the_dark_ground() {
        let teams = ["CT", "TERRORIST"].map(super::super::hud::team_color);
        let own = [Color32::BLACK, Color32::from_rgb(0, 0, 90), AMBER];
        let presets = PRESETS.iter().map(|(_, color)| *color);
        for color in presets.chain(teams).chain(own) {
            let Shades {
                text,
                dim,
                disabled,
            } = Shades::of(color);
            let ground = Color32::BLACK;
            assert!(contrast(text, ground) > 6.5, "{color:?}");
            assert!(contrast(dim, ground) > 4.4, "{color:?}");
            assert!(contrast(disabled, ground) > 1.95, "{color:?}");
            assert!(contrast(text, dim) > 1.5, "{color:?}");
            assert!(contrast(dim, disabled) > 2.0, "{color:?}");
            // The selection is the text's colour at an alpha of 100.
            let part = |v: u8| (f32::from(v) * 100.0 / 255.0) as u8;
            let selected = Color32::from_rgb(part(text.r()), part(text.g()), part(text.b()));
            assert!(contrast(text, selected) > 3.5, "{color:?}");
            assert!(contrast(dim, selected) > 2.0, "{color:?}");
        }
        // A colour that is bright enough stays as it was chosen.
        assert_eq!(Shades::of(PRESETS[1].1).text, PRESETS[1].1);
    }

    #[test]
    fn hue_saturation_and_brightness_give_the_colour_back() {
        let steps = [0u8, 1, 60, 127, 200, 254, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    let color = Color32::from_rgb(r, g, b);
                    assert_eq!(from_hsv(hsv_of(color)), color);
                }
            }
        }
        assert_eq!(
            from_hsv([1.0 / 3.0, 1.0, 1.0]),
            Color32::from_rgb(0, 255, 0)
        );
        assert_eq!(from_hsv([0.7, 0.0, 0.5]), Color32::from_rgb(128, 128, 128));
    }
}
