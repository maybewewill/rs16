//! The flat icons of the tiles, made of the player's own game files: guns and grenades are the
//! pictures of the HUD's weapon cards, equipment the picture of the original menu in one colour.

use cs_assets::scheme::{load_image_rgba, parse_hud_txt};
use cs_assets::spr::GoldSrcSprite;
use cs_vfs::Vfs;
use egui::{Color32, ColorImage};

use super::Item;
use crate::ui::hud::weapon_name_from_id;

/// Light below this is the striped ground of a card, and the noise around a picture.
const CARD_GROUND: f32 = 0.16;
const PICTURE_GROUND: f32 = 0.03;
/// The size of the cards, and the row their writing (`PRIMARY`) starts at.
const CARD: [usize; 2] = [170, 45];
const WRITING_TOP: usize = 32;
/// The frame of a card starts here.
const FRAME_TOP: usize = 42;
const ELITES: u8 = 10;

/// A picture of light alone, 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Light {
    pub size: [usize; 2],
    pub values: Vec<f32>,
}

impl Light {
    fn from_rgba(size: [usize; 2], rgba: &[u8]) -> Self {
        let light = |p: &[u8; 4]| {
            let [r, g, b, a] = p.map(|v| f32::from(v) / 255.0);
            (0.3 * r + 0.59 * g + 0.11 * b) * a
        };
        Self {
            size,
            values: rgba.as_chunks::<4>().0.iter().map(light).collect(),
        }
    }

    fn crop(&self, [x, y]: [usize; 2], size: [usize; 2]) -> Option<Self> {
        let [w, h] = size;
        if w == 0 || h == 0 || x + w > self.size[0] || y + h > self.size[1] {
            return None;
        }
        let row = |r: usize| {
            let from = (y + r) * self.size[0] + x;
            &self.values[from..from + w]
        };
        Some(Self {
            size,
            values: (0..h).flat_map(row).copied().collect(),
        })
    }

    /// Takes the ground away and spreads what is left over the whole range, so that a dark
    /// picture reads as well as a bright one.
    fn spread(&mut self, ground: f32) {
        let mut lit: Vec<f32> = self
            .values
            .iter()
            .copied()
            .filter(|v| *v > ground)
            .collect();
        lit.sort_by(f32::total_cmp);
        let Some(top) = lit.get(lit.len() * 17 / 20) else {
            return;
        };
        let range = (top - ground).max(0.05);
        for v in &mut self.values {
            *v = ((*v - ground) / range).clamp(0.0, 1.0).powf(0.8);
        }
    }

    /// The part something is drawn on.
    fn trimmed(&self) -> Option<Self> {
        let [w, h] = self.size;
        let lit = |x: usize, y: usize| self.values[y * w + x] > 0.05;
        let rows: Vec<usize> = (0..h)
            .filter(|&y| (0..w).filter(|&x| lit(x, y)).count() > 1)
            .collect();
        let columns: Vec<usize> = (0..w)
            .filter(|&x| (0..h).filter(|&y| lit(x, y)).count() > 1)
            .collect();
        let (left, right) = (*columns.first()?, *columns.last()?);
        let (top, bottom) = (*rows.first()?, *rows.last()?);
        self.crop([left, top], [right - left + 1, bottom - top + 1])
    }

    /// The largest picture of the same shape inside `space`, every pixel the mean of what it
    /// covers.
    fn fitted(&self, space: [usize; 2]) -> Self {
        let [w, h] = self.size;
        let scale = (space[0] as f32 / w as f32).min(space[1] as f32 / h as f32);
        let to = [w, h].map(|n| ((n as f32 * scale).round() as usize).max(1));
        // One pass along the rows, one along the columns.
        let mut wide = Vec::with_capacity(to[0] * h);
        for y in 0..h {
            let row = &self.values[y * w..(y + 1) * w];
            wide.extend((0..to[0]).map(|x| sample(w, to[0], x, |i| row[i])));
        }
        let mut values = Vec::with_capacity(to[0] * to[1]);
        for y in 0..to[1] {
            values.extend((0..to[0]).map(|x| sample(h, to[1], y, |i| wide[i * to[0] + x])));
        }
        Self { size: to, values }
    }

    /// Light that is added to the picture, in the colour it is drawn with.
    fn image(&self) -> ColorImage {
        let pixel = |v: &f32| {
            let v = (v * 255.0).round() as u8;
            Color32::from_rgb_additive(v, v, v)
        };
        ColorImage::new(self.size, self.values.iter().map(pixel).collect())
    }
}

/// The value at `at` of `to` pixels made of `from` pixels: a tent as wide as a source pixel, or as
/// a target pixel when the picture shrinks.
fn sample(from: usize, to: usize, at: usize, value: impl Fn(usize) -> f32) -> f32 {
    let step = from as f32 / to as f32;
    let reach = step.max(1.0);
    let middle = (at as f32 + 0.5) * step - 0.5;
    let first = (middle - reach).ceil().max(0.0) as usize;
    let last = ((middle + reach).floor().max(0.0) as usize).min(from - 1);
    let (mut sum, mut weights) = (0.0, 0.0);
    for i in first..=last {
        let weight = 1.0 - (i as f32 - middle).abs() / reach;
        sum += weight * value(i);
        weights += weight;
    }
    if weights > 0.0 { sum / weights } else { 0.0 }
}

/// Takes the writing out of a card. It stands at the left under the barrel, between the two
/// pistols of the elites.
fn without_writing(card: &mut Light, weapon: u8, primary: bool) {
    if card.size != CARD {
        return;
    }
    let writing = match weapon {
        ELITES => 40..136,
        _ if primary => 0..72,
        _ => 0..96,
    };
    let [w, h] = card.size;
    for y in WRITING_TOP..h {
        let row = &mut card.values[y * w..(y + 1) * w];
        if y >= FRAME_TOP {
            row.fill(0.0);
        } else {
            row[writing.clone()].fill(0.0);
        }
    }
}

/// The weapon on its HUD card.
fn card(vfs: &Vfs, weapon: u8, primary: bool) -> Option<Light> {
    let script = format!("sprites/{}.txt", weapon_name_from_id(weapon)?);
    let entries = parse_hud_txt(&vfs.read_string_lossy(&script).ok()?);
    let entry = entries
        .iter()
        .find(|e| e.name == "weapon" && e.resolution == 640)?;
    let sprite = GoldSrcSprite::load(vfs, &format!("sprites/{}.spr", entry.sprite_name)).ok()?;
    let frame = sprite.frames.first()?;
    // The light of these sprites stands in their alpha a second time.
    let mut rgba = frame.rgba.clone();
    rgba.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p[3] = 255);
    let sheet = Light::from_rgba([frame.width as usize, frame.height as usize], &rgba);
    let mut card = sheet.crop(
        [entry.x as usize, entry.y as usize],
        [entry.width as usize, entry.height as usize],
    )?;
    without_writing(&mut card, weapon, primary);
    Some(card)
}

fn picture(vfs: &Vfs, art: &str) -> Option<Light> {
    let image = load_image_rgba(vfs, &format!("gfx/vgui/{art}.tga")).ok()?;
    let size = [image.width as usize, image.height as usize];
    Some(Light::from_rgba(size, &image.rgba))
}

pub(super) fn light(vfs: &Vfs, item: &Item, primary: bool) -> Option<Light> {
    let (mut light, ground) = if item.weapon == 0 {
        (picture(vfs, item.art)?, PICTURE_GROUND)
    } else {
        (card(vfs, item.weapon, primary)?, CARD_GROUND)
    };
    light.spread(ground);
    light.trimmed()
}

/// The icon of `item` as large as it fits into `space` pixels.
pub(super) fn icon(vfs: &Vfs, item: &Item, primary: bool, space: [usize; 2]) -> Option<ColorImage> {
    Some(light(vfs, item, primary)?.fitted(space).image())
}

#[cfg(test)]
mod tests {
    use super::super::COLUMNS;
    use super::*;

    fn flat(size: [usize; 2], value: f32) -> Light {
        Light {
            size,
            values: vec![value; size[0] * size[1]],
        }
    }

    #[test]
    fn a_picture_keeps_its_shape_and_its_light() {
        let light = flat([170, 45], 0.5);
        for space in [[165, 38], [57, 57], [400, 90], [1, 1]] {
            let fitted = light.fitted(space);
            assert!(fitted.size[0] <= space[0] && fitted.size[1] <= space[1]);
            assert!(fitted.size[0] == space[0] || fitted.size[1] == space[1]);
            assert!(fitted.values.iter().all(|v| (v - 0.5).abs() < 1e-5));
        }
    }

    #[test]
    fn the_writing_goes_and_the_weapon_stays() {
        for (weapon, primary, gone, kept) in [
            (28, true, 71, 72),
            (26, false, 95, 96),
            (ELITES, false, 135, 136),
        ] {
            let mut card = flat(CARD, 1.0);
            without_writing(&mut card, weapon, primary);
            let at = |x: usize, y: usize| card.values[y * CARD[0] + x];
            assert_eq!((at(gone, 35), at(kept, 35)), (0.0, 1.0), "{weapon}");
            assert_eq!((at(gone, 31), at(kept, 44)), (1.0, 0.0), "{weapon}");
        }
        // The cards of another mod may look different.
        let mut other = flat([128, 45], 1.0);
        without_writing(&mut other, 28, true);
        assert_eq!(other, flat([128, 45], 1.0));
    }

    #[test]
    fn the_ground_goes_and_a_dark_picture_becomes_bright() {
        let mut light = flat([8, 4], 0.1);
        for i in [10, 11, 12, 18, 19, 20] {
            light.values[i] = 0.3;
        }
        light.spread(CARD_GROUND);
        let icon = light.trimmed().expect("something is drawn");
        assert_eq!(icon, flat([3, 2], 1.0));
        assert_eq!(flat([8, 4], 0.0).trimmed(), None);
    }

    /// Reads a real game folder: every item that is no ammo has an icon that fills its place.
    #[test]
    fn the_game_files_have_an_icon_for_every_item() {
        let Ok(vfs) = Vfs::discover(None, cs_vfs::VfsConfig::default()) else {
            eprintln!("SKIPPED: no game directory (set CS16_GAMEDIR)");
            return;
        };
        for (i, column) in COLUMNS.iter().enumerate() {
            for item in column.items.iter().filter(|item| !item.is_ammo()) {
                let light = light(&vfs, item, i == 2 || i == 3).expect(item.command);
                let lit = light.values.iter().filter(|v| **v > 0.3).count();
                let share = lit as f32 / light.values.len() as f32;
                assert!(share > 0.15, "{} {:?} {share}", item.command, light.size);
                let image = icon(&vfs, item, i == 2 || i == 3, [165, 38]).expect(item.command);
                assert!(image.size[0] == 165 || image.size[1] == 38);
                assert!(image.pixels.iter().all(|p| p.a() == 0));
            }
        }
    }
}
