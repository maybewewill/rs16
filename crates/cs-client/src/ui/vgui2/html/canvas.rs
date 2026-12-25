//! The picture of a page. The original's browser gives the game one picture, too, and the game shows
//! it like any other.

use egui::Color32;

use super::color::Rgba;
use super::css::Lines;
use super::fonts::{Loader, Word};
use super::layout::{Item, Measure, Page};

pub(super) fn color32([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub(super) struct Canvas {
    pub size: [i32; 2],
    pub pixels: Vec<Color32>,
    /// How much may still be painted: a page may paint over itself without end.
    left: i64,
}

/// The number of times that a page may paint its whole picture.
const MAX_LAYERS: i64 = 100;

impl Canvas {
    pub(super) fn new(size: [i32; 2], color: Color32) -> Self {
        let size = size.map(|side| side.max(1));
        Self {
            size,
            pixels: vec![color; (size[0] * size[1]) as usize],
            left: MAX_LAYERS * i64::from(size[0]) * i64::from(size[1]),
        }
    }

    /// The part of an area that is on the picture, from and to, for a paint that takes `work` steps
    /// for each pixel. It is empty when the page has painted enough.
    fn paints(&mut self, area: [i32; 4], work: i64) -> [i32; 4] {
        let [left, top, right, bottom] = self.seen(area);
        let size = i64::from((right - left).max(0)) * i64::from((bottom - top).max(0));
        self.left -= size * work;
        if self.left < 0 {
            return [0; 4];
        }
        [left, top, right, bottom]
    }

    /// The part of an area that is on the picture: from and to.
    fn seen(&self, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        let to = |from: i32, length: i32, side: usize| {
            from.saturating_add(length).clamp(0, self.size[side])
        };
        [x.max(0), y.max(0), to(x, w, 0), to(y, h, 1)]
    }

    fn put(&mut self, x: i32, y: i32, color: Color32) {
        let pixel = &mut self.pixels[(y * self.size[0] + x) as usize];
        let rest = 255 - u32::from(color.a());
        let mix = |below: u8, over: u8| {
            over.saturating_add(((u32::from(below) * rest + 127) / 255) as u8)
        };
        *pixel = Color32::from_rgba_premultiplied(
            mix(pixel.r(), color.r()),
            mix(pixel.g(), color.g()),
            mix(pixel.b(), color.b()),
            mix(pixel.a(), color.a()),
        );
    }

    fn fill(&mut self, area: [i32; 4], color: Color32) {
        let [left, top, right, bottom] = self.paints(area, 1);
        for y in top..bottom {
            for x in left..right {
                self.put(x, y, color);
            }
        }
    }

    /// A disc, or a circle with a line of one pixel. Each pixel counts by the part that is covered.
    fn dot(&mut self, area: [i32; 4], color: Color32, full: bool) {
        const PARTS: i32 = 8;
        let [x0, y0, size, _] = area;
        let radius = size as f32 / 2.0;
        let [left, top, right, bottom] = self.paints(area, i64::from(PARTS * PARTS));
        for y in top..bottom {
            for x in left..right {
                let mut hits = 0;
                for part in 0..PARTS * PARTS {
                    let at = |pixel: i32, part: i32| {
                        pixel as f32 + (part as f32 + 0.5) / PARTS as f32 - radius
                    };
                    let far = at(x - x0, part % PARTS).hypot(at(y - y0, part / PARTS));
                    hits += i32::from(far <= radius && (full || far >= radius - 1.0));
                }
                self.put(
                    x,
                    y,
                    color.gamma_multiply(hits as f32 / (PARTS * PARTS) as f32),
                );
            }
        }
    }

    fn word(&mut self, loader: &mut Loader<'_>, word: &Word, x: i32, y: i32) {
        for part in loader.word(word).iter() {
            let (x, y) = (x + part.x, y + part.y);
            let [left, top, right, bottom] = self.paints([x, y, part.size[0], part.size[1]], 1);
            for row in top..bottom {
                for column in left..right {
                    let at = (row - y) * part.size[0] + column - x;
                    self.put(column, row, part.pixels[at as usize]);
                }
            }
        }
    }

    /// The lines of a text: below, through and above.
    fn decorate(&mut self, [x, y, width]: [i32; 3], ascent: i32, lines: Lines, color: Color32) {
        for (on, y) in [
            (lines.under, y + 1),
            (lines.through, y - ascent + 2 * ascent / 3),
            (lines.over, y - ascent),
        ] {
            if on {
                self.fill([x, y, width, 1], color);
            }
        }
    }

    /// Paints `page` with its corner at `origin`; the link `hot` is under the mouse.
    pub(super) fn page(
        &mut self,
        page: &Page,
        origin: [i32; 2],
        loader: &mut Loader<'_>,
        hot: Option<usize>,
    ) {
        let place = |[x, y, w, h]: [i32; 4]| [x + origin[0], y + origin[1], w, h];
        for item in &page.items {
            match item {
                Item::Fill(area, color) => self.fill(place(*area), color32(*color)),
                Item::Dot(area, color, full) => self.dot(place(*area), color32(*color), *full),
                Item::Text {
                    x,
                    y,
                    width,
                    text,
                    style,
                    under,
                } => {
                    let m = loader.metrics(&style.font);
                    // Letters may stand out of their line, but not by more than their height.
                    let far = 2 * (m.ascent + m.descent);
                    let [x, y, ..] = place([*x, *y, 0, 0]);
                    let [left, top, right, bottom] =
                        self.seen([x - far, y - far, width + 2 * far, 2 * far]);
                    if left >= right || top >= bottom {
                        continue;
                    }
                    let look = style.look[usize::from(hot.is_some() && style.link == hot)];
                    let color = color32(look.line_color);
                    let (mut below, mut above) = (look.lines, Lines::default());
                    (below.through, above.through) = (false, look.lines.through);
                    self.decorate([x, y, *width], m.ascent, below, color);
                    if !text.trim().is_empty() {
                        let word = Word {
                            font: style.font.clone(),
                            text: text.clone(),
                            spacing: style.letter_spacing,
                            color: look.color,
                            under: *under,
                        };
                        self.word(loader, &word, x, y);
                    }
                    self.decorate([x, y, *width], m.ascent, above, color);
                }
            }
        }
    }
}
