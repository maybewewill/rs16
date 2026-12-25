//! The fonts of a page: which file a family is, its size as Windows gives it, and the pixels of
//! its letters.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cs_assets::vgui_font::{
    LCD_OPACITY, LcdGlyph, SchemeFontVariant, VguiTrueTypeFont, is_exact_font_source,
    resolve_font_bytes,
};
use cs_vfs::Vfs;
use egui::Color32;

use super::color::Rgba;
use super::layout::{Measure, Metrics};
use super::style::Font;
use crate::ui::vgui2::font_atlas::VguiFontAtlas;

/// Files of the families that the game itself does not use: normal, bold, italic and both.
const FILES: [(&str, [&str; 4]); 13] = [
    ("times new roman", ["times", "timesbd", "timesi", "timesbi"]),
    ("georgia", ["georgia", "georgiab", "georgiai", "georgiaz"]),
    ("comic sans ms", ["comic", "comicbd", "comici", "comicz"]),
    ("impact", ["impact", "", "", ""]),
    ("lucida console", ["lucon", "", "", ""]),
    ("lucida sans unicode", ["l_10646", "", "", ""]),
    ("segoe ui", ["segoeui", "segoeuib", "segoeuii", "segoeuiz"]),
    ("segoe ui symbol", ["seguisym", "", "", ""]),
    ("calibri", ["calibri", "calibrib", "calibrii", "calibriz"]),
    ("consolas", ["consola", "consolab", "consolai", "consolaz"]),
    ("microsoft sans serif", ["micross", "", "", ""]),
    ("palatino linotype", ["pala", "palab", "palai", "palabi"]),
    ("arial black", ["ariblk", "", "", ""]),
];
const FOLDERS: [&str; 4] = [
    r"C:\Windows\Fonts",
    "/usr/share/fonts/truetype/msttcorefonts",
    "/usr/share/fonts/truetype/liberation2",
    "/usr/share/fonts/truetype/liberation",
];
/// The page's own font, with a free one of the same widths for systems without it.
const DEFAULT: &str = "times new roman";
const FREE_DEFAULT: [&str; 4] = [
    "LiberationSerif-Regular",
    "LiberationSerif-Bold",
    "LiberationSerif-Italic",
    "LiberationSerif-BoldItalic",
];
/// Where the browser looks for signs that the font of the text does not have.
const FALLBACKS: [&str; 3] = ["lucida sans unicode", "segoe ui symbol", "arial"];

const MAX_FACES: usize = 64;
const MAX_GLYPHS: usize = 8192;
const MAX_WORDS: usize = 4096;
/// The widest picture of a part of a word: a page may have a word without end.
const MAX_PICTURE: i32 = 1024;

/// One font file.
struct Face {
    font: VguiTrueTypeFont,
    /// The file has no bold or no slanted letters, so Windows makes them.
    make_bold: bool,
    make_italic: bool,
    glyphs: HashMap<(char, u32), Option<Arc<LcdGlyph>>>,
}

type FaceKey = (String, bool, bool);

/// Part of a word, ready to be painted: its picture and the place of it from the pen.
pub(super) struct Picture {
    pub x: i32,
    pub y: i32,
    pub size: [i32; 2],
    pub pixels: Vec<Color32>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Word {
    pub font: Font,
    pub text: String,
    pub spacing: i32,
    pub color: Rgba,
    /// The colour of the page behind it. Each third of a pixel is mixed with it on its own.
    pub under: Rgba,
}

/// The fonts in use. They stay as long as the program's window does.
#[derive(Default)]
pub(super) struct Fonts {
    faces: HashMap<FaceKey, Option<Face>>,
    words: HashMap<Word, Arc<Vec<Picture>>>,
}

/// The fonts with the game's files, where a system without its own finds them.
pub(super) struct Loader<'a> {
    pub fonts: &'a mut Fonts,
    pub vfs: Option<&'a Vfs>,
}

/// The names that stand for another family.
fn real_name(family: &str) -> &str {
    match family {
        "sans-serif" | "helvetica" => "arial",
        "serif" | "times" | "ms serif" => DEFAULT,
        "monospace" | "courier" => "courier new",
        "cursive" => "comic sans ms",
        "fantasy" => "impact",
        "ms sans serif" => "microsoft sans serif",
        other => other,
    }
}

fn read(vfs: Option<&Vfs>, name: &str) -> Option<Vec<u8>> {
    let file = format!("{name}.ttf");
    let packed = vfs.and_then(|v| v.read_bytes(&format!("fonts/{file}")).ok());
    let folders = FOLDERS.iter().map(std::path::Path::new);
    packed.or_else(|| {
        folders
            .map(|folder| folder.join(&file))
            .find_map(|path| std::fs::read(path).ok())
    })
}

/// The file of exactly this family, and whether bold and slanted letters have to be made.
fn load_exact(vfs: Option<&Vfs>, (family, bold, italic): &FaceKey) -> Option<Face> {
    let (bold, italic) = (*bold, *italic);
    let face = |bytes, make_bold, make_italic| {
        Some(Face {
            font: VguiTrueTypeFont::from_bytes(bytes).ok()?,
            make_bold,
            make_italic,
            glyphs: HashMap::new(),
        })
    };
    if let Some((_, files)) = FILES.iter().find(|(name, _)| name == family) {
        for (b, i) in [
            (bold, italic),
            (bold, false),
            (false, italic),
            (false, false),
        ] {
            let file = files[usize::from(b) + 2 * usize::from(i)];
            if (b && !bold) || (i && !italic) || file.is_empty() {
                continue;
            }
            if let Some(bytes) = read(vfs, file) {
                return face(bytes, bold && !b, italic && !i);
            }
        }
        return None;
    }
    let variant = SchemeFontVariant {
        name: family.clone(),
        weight: if bold { 700 } else { 400 },
        italic,
        ..SchemeFontVariant::default()
    };
    let (bytes, source) = resolve_font_bytes(vfs, &variant, &[]).ok()?;
    if !is_exact_font_source(family, bold, italic, &source) {
        return None;
    }
    // Tahoma is the only one of these without slanted letters.
    let made = face(bytes, false, italic && family == "tahoma")?;
    Some(Face {
        make_bold: bold && !made.font.is_native_bold(),
        ..made
    })
}

/// Something to read on a system without any of the fonts.
fn load_any(vfs: Option<&Vfs>, bold: bool, italic: bool) -> Option<Face> {
    let free = FREE_DEFAULT[usize::from(bold) + 2 * usize::from(italic)];
    let font = read(vfs, free).and_then(|bytes| VguiTrueTypeFont::from_bytes(bytes).ok());
    let font = font.or_else(|| {
        let variant = SchemeFontVariant {
            name: "arial".to_string(),
            weight: if bold { 700 } else { 400 },
            italic,
            ..SchemeFontVariant::default()
        };
        let (bytes, _) = resolve_font_bytes(vfs, &variant, &[]).ok()?;
        VguiTrueTypeFont::from_bytes(bytes).ok()
    });
    let font = font.or_else(|| Some(VguiFontAtlas::load_embedded_fallback_ttf("arial", bold)?.0));
    Some(Face {
        font: font?,
        make_bold: false,
        make_italic: false,
        glyphs: HashMap::new(),
    })
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn i32_at(data: &[u8], at: usize) -> Option<i32> {
    Some(i32::from(u16_at(data, at)? as i16))
}

fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize::from(u16_at(font, 4)?);
    let long = |at: usize| {
        Some((usize::from(u16_at(font, at)?) << 16) | usize::from(u16_at(font, at + 2)?))
    };
    let entry = (0..count)
        .map(|i| 12 + 16 * i)
        .find(|at| font.get(*at..at + 4) == Some(tag.as_slice()))?;
    let from = long(entry + 8)?;
    font.get(from..from.checked_add(long(entry + 12)?)?)
}

/// What `GetTextMetrics` says for `CreateFont(-pixels)`: the `VDMX` table for hinted sizes, else
/// the rounded Windows metrics. Proven against Windows for 12 families, sizes 6 to 59.
fn windows_metrics(font: &[u8], pixels: i32) -> Option<Metrics> {
    let em = i32::from(u16_at(table(font, b"head")?, 18)?).max(1);
    let os2 = table(font, b"OS/2")?;
    let hhea = table(font, b"hhea")?;
    let win = [i32::from(u16_at(os2, 74)?), i32::from(u16_at(os2, 76)?)];
    let gap = i32_at(hhea, 8)? - (win[0] + win[1] - i32_at(hhea, 4)? + i32_at(hhea, 6)?);
    let scale = |v: i32| (v * pixels + em / 2) / em;
    let hinted = || {
        let d = table(font, b"VDMX")?;
        let ratios = usize::from(u16_at(d, 4)?);
        let group = (0..ratios).find(|i| {
            let at = 6 + i * 4;
            matches!(d.get(at..at + 4), Some([1, x, y0, y1]) if (y0..=y1).contains(&x))
        })?;
        let at = usize::from(u16_at(d, 6 + ratios * 4 + group * 2)?);
        let sizes = (0..usize::from(u16_at(d, at)?)).map(|i| at + 4 + i * 6);
        let entry = sizes
            .into_iter()
            .find(|e| u16_at(d, *e).map(i32::from) == Some(pixels))?;
        Some((i32_at(d, entry + 2)?, -i32_at(d, entry + 4)?))
    };
    let (ascent, descent) = hinted().unwrap_or_else(|| (scale(win[0]), scale(win[1])));
    Some(Metrics {
        ascent,
        descent,
        lead: scale(gap.max(0)),
    })
}

impl Face {
    fn glyph(&mut self, c: char, pixels: u32) -> Option<Arc<LcdGlyph>> {
        if self.glyphs.len() >= MAX_GLYPHS {
            self.glyphs.clear();
        }
        let (bold, italic) = (self.make_bold, self.make_italic);
        let made = self.glyphs.entry((c, pixels)).or_insert_with(|| {
            let mut glyph = self.font.rasterize_glyph_lcd(c, pixels as f32)?;
            if italic {
                slant(&mut glyph);
            }
            if bold {
                embolden(&mut glyph);
            }
            Some(Arc::new(glyph))
        });
        made.clone()
    }
}

/// Letters that Windows slants itself lean over by about a fifth of their height.
fn slant(glyph: &mut LcdGlyph) {
    let lean = |y: i32| -(y * 21).div_euclid(100);
    let (top, bottom) = (glyph.offset_y, glyph.offset_y + glyph.height as i32);
    let (right, left) = (lean(top), lean(bottom));
    let width = glyph.width + (right - left).max(0) as u32;
    let mut levels = vec![[0; 3]; (width * glyph.height) as usize];
    for y in 0..glyph.height {
        let shift = (lean(top + y as i32) - left) as u32;
        for x in 0..glyph.width {
            levels[(y * width + x + shift) as usize] = glyph.levels[(y * glyph.width + x) as usize];
        }
    }
    glyph.offset_x += left;
    glyph.width = width;
    glyph.levels = levels;
}

/// Letters that Windows makes bold itself are painted twice, one pixel apart.
fn embolden(glyph: &mut LcdGlyph) {
    glyph.advance_x += 1;
    if glyph.width == 0 {
        return;
    }
    let width = glyph.width + 1;
    let mut levels = vec![[0u8; 3]; (width * glyph.height) as usize];
    for (at, level) in glyph.levels.iter().enumerate() {
        let (x, y) = (at as u32 % glyph.width, at as u32 / glyph.width);
        for to in [x, x + 1] {
            let pixel = &mut levels[(y * width + to) as usize];
            for (new, old) in pixel.iter_mut().zip(level) {
                *new = (*new).max(*old);
            }
        }
    }
    glyph.width = width;
    glyph.levels = levels;
}

impl Fonts {
    /// The fonts that belong to this window.
    pub(super) fn of(ctx: &egui::Context) -> Arc<Mutex<Self>> {
        let id = egui::Id::unique("cs16_page_fonts");
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Self>>>(id).clone())
    }
}

impl Loader<'_> {
    fn load(&mut self, key: &FaceKey) -> bool {
        if !self.fonts.faces.contains_key(key) {
            if self.fonts.faces.len() >= MAX_FACES {
                self.fonts.faces.clear();
            }
            let face = match key.0.as_str() {
                "" => load_any(self.vfs, key.1, key.2),
                _ => load_exact(self.vfs, key),
            };
            self.fonts.faces.insert(key.clone(), face);
        }
        self.fonts.faces.get(key).is_some_and(Option::is_some)
    }

    /// The first family that there is a file for.
    fn face(&mut self, font: &Font) -> FaceKey {
        let families = font.families.iter().map(|f| real_name(f));
        for family in families.chain([DEFAULT]) {
            let key = (family.to_string(), font.bold, font.italic);
            if self.load(&key) {
                return key;
            }
        }
        let key = (String::new(), font.bold, font.italic);
        self.load(&key);
        key
    }

    fn glyph(&mut self, key: &FaceKey, c: char, pixels: u32) -> Option<Arc<LcdGlyph>> {
        // A place where a word may be cut is not painted.
        if matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{feff}') {
            return None;
        }
        let c = if c == '\u{a0}' { ' ' } else { c };
        let mut of = |key: &FaceKey| {
            let face = self.fonts.faces.get_mut(key)?.as_mut()?;
            face.glyph(c, pixels)
        };
        if let Some(glyph) = of(key) {
            return Some(glyph);
        }
        for family in FALLBACKS {
            let other = (family.to_string(), key.1, key.2);
            if self.load(&other) {
                let face = self.fonts.faces.get_mut(&other).and_then(Option::as_mut);
                if let Some(glyph) = face.and_then(|f| f.glyph(c, pixels)) {
                    return Some(glyph);
                }
            }
        }
        None
    }

    /// The pictures of a word.
    pub(super) fn word(&mut self, word: &Word) -> Arc<Vec<Picture>> {
        if let Some(done) = self.fonts.words.get(word) {
            return done.clone();
        }
        let key = self.face(&word.font);
        let (mut out, mut part, mut pen) = (Vec::new(), Vec::new(), 0);
        let mut start = 0;
        for c in word.text.chars() {
            if let Some(glyph) = self.glyph(&key, c, word.font.pixels) {
                part.push((pen, glyph.clone()));
                pen += glyph.advance_x;
            }
            pen += word.spacing;
            if (pen - start).abs() > MAX_PICTURE {
                out.extend(picture(&part, word));
                part.clear();
                start = pen;
            }
        }
        out.extend(picture(&part, word));
        if self.fonts.words.len() >= MAX_WORDS {
            self.fonts.words.clear();
        }
        let out = Arc::new(out);
        self.fonts.words.insert(word.clone(), out.clone());
        out
    }
}

fn picture(glyphs: &[(i32, Arc<LcdGlyph>)], word: &Word) -> Option<Picture> {
    let inked = || glyphs.iter().filter(|(_, g)| g.width > 0 && g.height > 0);
    let left = inked().map(|(pen, g)| pen + g.offset_x).min()?;
    let top = inked().map(|(_, g)| g.offset_y).min()?;
    let right = inked()
        .map(|(pen, g)| pen + g.offset_x + g.width as i32)
        .max()?;
    let bottom = inked().map(|(_, g)| g.offset_y + g.height as i32).max()?;
    let size = [(right - left) as usize, (bottom - top) as usize];
    if size[0] > 2 * MAX_PICTURE as usize || size[1] > 2 * MAX_PICTURE as usize {
        return None;
    }
    let mut levels = vec![[0u8; 3]; size[0] * size[1]];
    for (pen, glyph) in inked() {
        let (x0, y0) = (pen + glyph.offset_x - left, glyph.offset_y - top);
        for (at, level) in glyph.levels.iter().enumerate() {
            let x = x0 as usize + at % glyph.width as usize;
            let y = y0 as usize + at / glyph.width as usize;
            for (new, old) in levels[y * size[0] + x].iter_mut().zip(level) {
                *new = (*new).max(*old);
            }
        }
    }
    let ink = u32::from(word.color[3]);
    let pixels = levels.iter().map(|level| {
        if *level == [0; 3] {
            return Color32::TRANSPARENT;
        }
        let [r, g, b] = [0, 1, 2].map(|i| {
            let opacity = u32::from(LCD_OPACITY[usize::from(level[i]).min(6)]) * ink / 255;
            let (over, below) = (u32::from(word.color[i]), u32::from(word.under[i]));
            ((over * opacity + below * (255 - opacity) + 127) / 255) as u8
        });
        Color32::from_rgb(r, g, b)
    });
    Some(Picture {
        x: left,
        y: top,
        size: size.map(|side| side as i32),
        pixels: pixels.collect(),
    })
}

impl Measure for Loader<'_> {
    fn width(&mut self, font: &Font, text: &str) -> i32 {
        let key = self.face(font);
        let advances = text.chars().map(|c| {
            let glyph = self.glyph(&key, c, font.pixels);
            glyph.map_or(0, |g| i64::from(g.advance_x))
        });
        advances.sum::<i64>().clamp(0, 1_000_000) as i32
    }

    fn metrics(&mut self, font: &Font) -> Metrics {
        let key = self.face(font);
        let face = self.fonts.faces.get(&key).and_then(Option::as_ref);
        let pixels = font.pixels as i32;
        let known = face.and_then(|f| windows_metrics(f.font.raw_bytes(), pixels));
        known.unwrap_or(Metrics {
            ascent: pixels,
            descent: pixels / 4,
            lead: 0,
        })
    }
}
