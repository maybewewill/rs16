//! Puts the boxes of a page to their places. Everything is in whole pixels, as in the browser of
//! build 10210: a page looks right only with the same rounding.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use super::boxes::{Boxed, Kind, Sign};
use super::color::{self, Rgba};
use super::css::{Align, Line};
use super::lines::edge;
use super::style::{Border, Font, Size, Style};

/// No place or size goes beyond this.
pub(super) const LIMIT: i32 = 1_000_000;
/// More than this is not painted.
const MAX_ITEMS: usize = 200_000;

/// The size of a font, in pixels. `lead` is the space below a line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Metrics {
    pub ascent: i32,
    pub descent: i32,
    pub lead: i32,
}

/// Knows the fonts. The tests bring their own.
pub(super) trait Measure {
    fn width(&mut self, font: &Font, text: &str) -> i32;
    fn metrics(&mut self, font: &Font) -> Metrics;
}

/// Something to paint: left, top, width and height.
#[derive(Debug, Clone)]
pub(super) enum Item {
    Fill([i32; 4], Rgba),
    /// A disc or a circle.
    Dot([i32; 4], Rgba, bool),
    Text {
        x: i32,
        /// The baseline.
        y: i32,
        width: i32,
        text: String,
        style: Rc<Style>,
        /// The colour of the page behind the text.
        under: Rgba,
    },
}

/// A page that is ready to be painted.
pub(super) struct Page {
    pub items: Vec<Item>,
    pub width: i32,
    pub height: i32,
}

/// The room of a block for its content.
#[derive(Clone, Copy)]
pub(super) struct Area {
    pub x: i32,
    pub w: i32,
    pub under: Rgba,
}

/// Margins that fall together into one.
#[derive(Debug, Clone, Copy, Default)]
struct Strut {
    most: i32,
    least: i32,
    /// One of them is not the browser's own.
    real: bool,
}

impl Strut {
    fn add(&mut self, margin: i32, quirk: bool) {
        self.most = self.most.max(margin);
        self.least = self.least.min(margin);
        self.real |= margin != 0 && !quirk;
    }

    fn join(self, other: Self) -> Self {
        Self {
            most: self.most.max(other.most),
            least: self.least.min(other.least),
            real: self.real || other.real,
        }
    }

    fn height(self) -> i32 {
        self.most + self.least
    }
}

/// The place where the next block goes.
#[derive(Default)]
pub(super) struct Flow {
    y: i32,
    /// The margins that wait to be added, from before the edge of the page and from after it.
    outer: Strut,
    inner: Strut,
    /// At the upper edge of a cell or the page: the browser's own margins do not count there.
    edge: bool,
    /// The blocks whose upper side is where the next thing goes.
    pending: Vec<usize>,
}

/// A box that is laid out but has no place yet.
pub(super) struct Placed {
    pub items: Range<usize>,
    pub width: i32,
    pub height: i32,
    /// From the top to the baseline of the last line.
    pub baseline: i32,
}

pub(super) struct Layout<'a> {
    measure: &'a mut dyn Measure,
    metrics: HashMap<Font, Metrics>,
    pub quirks: bool,
    /// The width of the window; percentages of inline elements count from it.
    pub width: i32,
    /// What to paint, with its order; text has the last one.
    pub items: Vec<(u32, Item)>,
    order: u32,
    tops: Vec<Option<i32>>,
    /// The sign of a list item that waits for the first line.
    waiting: Option<(Sign, Rc<Style>, i32, Rgba)>,
    /// The baseline of the last line.
    baseline: i32,
    right: i32,
}

/// Lays `root` out for a window of this width.
pub(super) fn layout(
    root: &Boxed,
    width: i32,
    quirks: bool,
    under: Rgba,
    measure: &mut dyn Measure,
) -> Page {
    let mut l = Layout {
        measure,
        metrics: HashMap::new(),
        quirks,
        width,
        items: Vec::new(),
        order: 0,
        tops: Vec::new(),
        waiting: None,
        baseline: 0,
        right: 0,
    };
    let area = Area {
        x: 0,
        w: width,
        under,
    };
    let mut flow = Flow::default();
    l.block(root, area, Align::Auto, &mut flow);
    let mut size = [l.right.max(width), flow.y];
    l.items.sort_by_key(|(order, _)| *order);
    let items: Vec<Item> = l.items.into_iter().map(|(_, item)| item).collect();
    for item in &items {
        let (right, bottom) = match item {
            Item::Fill([x, y, w, h], _) | Item::Dot([x, y, w, h], ..) => (x + w, y + h),
            Item::Text { x, y, width, .. } => (x + width, *y),
        };
        size = [size[0].max(right), size[1].max(bottom)];
    }
    Page {
        items,
        width: size[0].min(LIMIT),
        height: size[1].min(LIMIT),
    }
}

impl Layout<'_> {
    pub(super) fn next_order(&mut self) -> u32 {
        self.order += 1;
        self.order
    }

    pub(super) fn metrics(&mut self, font: &Font) -> Metrics {
        if let Some(known) = self.metrics.get(font) {
            return *known;
        }
        let made = self.measure.metrics(font);
        self.metrics.insert(font.clone(), made);
        made
    }

    pub(super) fn text_width(&mut self, style: &Style, text: &str) -> i32 {
        if style.font.pixels == 0 {
            return 0;
        }
        let spacing = text.chars().count() as i64 * i64::from(style.letter_spacing);
        let width = i64::from(self.measure.width(&style.font, text)) + spacing;
        width.clamp(-i64::from(LIMIT), i64::from(LIMIT)) as i32
    }

    pub(super) fn move_items(&mut self, items: &Range<usize>, dx: i32, dy: i32) {
        for (_, item) in &mut self.items[items.clone()] {
            match item {
                Item::Fill([x, y, ..], _) | Item::Dot([x, y, ..], ..) | Item::Text { x, y, .. } => {
                    *x += dx;
                    *y += dy;
                }
            }
        }
    }

    /// Gives the waiting margins their place.
    fn resolve(&mut self, flow: &mut Flow) {
        let dropped = flow.edge && !flow.inner.real;
        let inner = if dropped {
            Strut::default()
        } else {
            flow.inner
        };
        let height = flow.outer.join(inner).height();
        flow.y = (flow.y + height).clamp(-LIMIT, LIMIT);
        for top in flow.pending.drain(..) {
            self.tops[top] = Some(flow.y);
        }
        (flow.outer, flow.inner) = (Strut::default(), Strut::default());
        flow.edge = false;
    }

    /// The width of a block with its padding and its border, in `room`.
    fn block_width(&mut self, b: &Boxed, room: i32, margins: i32) -> i32 {
        let style = &b.style;
        if let Kind::Table(table) = &b.kind {
            return self.table_width(table, style, room, margins);
        }
        let sides = edge(style, 1, room) + edge(style, 3, room);
        let mut width = match style.width {
            Size::Auto => room - margins,
            size => size.of(room) + sides,
        };
        if style.max_width != Size::Auto {
            width = width.min(style.max_width.of(room) + sides);
        }
        if style.min_width != Size::Auto {
            width = width.max(style.min_width.of(room) + sides);
        }
        width.clamp(sides.max(0), LIMIT)
    }

    fn block(&mut self, b: &Boxed, area: Area, align: Align, flow: &mut Flow) {
        let style = &b.style;
        let margins = [3, 1].map(|side| style.margin[side].of(area.w));
        let is_table = matches!(b.kind, Kind::Table(_));
        let width = self.block_width(b, area.w, margins[0] + margins[1]);
        let free = area.w - width;
        let auto = [3, 1].map(|side| style.margin[side] == Size::Auto);
        let sized = is_table || style.width != Size::Auto || style.max_width != Size::Auto;
        let left = match (auto, align) {
            _ if !sized => margins[0],
            ([true, true], _) => (free / 2).max(0),
            ([true, false], _) => (free - margins[1]).max(0),
            ([false, false], Align::BoxCenter) => {
                ((free - margins[0] - margins[1]) / 2).max(0) + margins[0]
            }
            ([false, false], Align::BoxRight) => (free - margins[1]).max(0),
            _ => margins[0],
        };
        let x = area.x + left;
        self.right = self.right.max(x + width);

        flow.inner.add(style.margin[0].of(area.w), style.quirk[0]);
        let order = self.next_order();
        let id = self.tops.len();
        self.tops.push(None);
        flow.pending.push(id);
        // A table paints its border itself.
        let (above, below) = if is_table {
            (0, 0)
        } else {
            (edge(style, 0, area.w), edge(style, 2, area.w))
        };
        if b.is_root || is_table || above > 0 {
            self.resolve(flow);
        }
        flow.y += above;
        let inside = Area {
            x: x + edge(style, 3, area.w),
            w: (width - edge(style, 1, area.w) - edge(style, 3, area.w)).max(0),
            under: color::over(style.background, area.under),
        };
        if b.is_body {
            flow.outer = flow.outer.join(flow.inner);
            flow.inner = Strut::default();
            flow.edge = self.quirks;
        }
        if let Some(sign) = &b.sign {
            self.waiting = Some((sign.clone(), style.clone(), inside.x, inside.under));
        }
        match &b.kind {
            Kind::Table(table) => {
                let y = flow.y;
                flow.y = y + self.table(table, style, [x, y, width], area.under);
            }
            _ => self.content(b, inside, flow),
        }
        if b.sign.is_some() && self.waiting.is_some() {
            // An empty item has a line of its own.
            self.resolve(flow);
            let (up, down) = self.line_height(style);
            self.sign(flow.y + up);
            flow.y += up + down;
        }
        let fixed = match style.height {
            Size::Px(height) if !is_table => Some(height),
            _ => None,
        };
        if let Some(height) = fixed.filter(|h| *h > 0 || below > 0) {
            if self.tops[id].is_none() {
                self.resolve(flow);
            }
            let top = self.tops[id].unwrap_or(flow.y);
            flow.y = top + above + height + below;
            (flow.outer, flow.inner) = (Strut::default(), Strut::default());
        } else if b.is_root || below > 0 {
            self.resolve_end(flow, b.is_body && self.quirks);
            flow.y += below;
        }
        if b.is_body {
            flow.outer = flow.outer.join(flow.inner);
            flow.inner = Strut::default();
            flow.edge = false;
        }
        match self.tops[id] {
            Some(top) if !is_table && style.visible => {
                let border = style.border;
                let area = [x, top, width, flow.y - top];
                self.frame(area, style.background, &border, order);
            }
            Some(_) => {}
            None => flow.pending.retain(|have| *have != id),
        }
        flow.inner.add(style.margin[2].of(area.w), style.quirk[1]);
    }

    /// The margins at the lower edge of a box that keeps them inside.
    fn resolve_end(&mut self, flow: &mut Flow, drop_quirks: bool) {
        if drop_quirks && !flow.inner.real {
            flow.inner = Strut::default();
        }
        self.resolve(flow);
    }

    fn content(&mut self, b: &Boxed, area: Area, flow: &mut Flow) {
        match &b.kind {
            Kind::Blocks(kids) => {
                for kid in kids {
                    self.block(kid, area, b.style.align, flow);
                }
            }
            Kind::Lines(pieces) if !pieces.is_empty() => {
                self.resolve(flow);
                flow.y = self.lines(pieces, &b.style, area, flow.y).min(LIMIT);
            }
            _ => {}
        }
    }

    /// Lays the inside of a cell out from the place 0 down and gives its height.
    pub(super) fn cell(&mut self, b: &Boxed, area: Area) -> i32 {
        let mut flow = Flow {
            edge: self.quirks,
            ..Flow::default()
        };
        self.content(b, area, &mut flow);
        self.resolve_end(&mut flow, self.quirks);
        flow.y.max(0)
    }

    /// Lays a box of a line out at the place 0, 0.
    pub(super) fn atom(&mut self, b: &Boxed, room: i32, under: Rgba) -> Placed {
        let style = &b.style;
        let from = self.items.len();
        let waiting = self.waiting.take();
        let margins = [0, 1, 2, 3].map(|side| style.margin[side].of(room));
        let outside = margins[1] + margins[3];
        let is_table = matches!(b.kind, Kind::Table(_));
        let width = if is_table || style.width != Size::Auto {
            self.block_width(b, room, outside)
        } else {
            let (min, max) = self.widths(b);
            max.min(room).max(min) - outside
        };
        let top = margins[0];
        let above = edge(style, 0, room);
        let below = edge(style, 2, room);
        self.baseline = i32::MIN;
        let height = match &b.kind {
            Kind::Table(table) => self.table(table, style, [margins[3], top, width], under),
            _ => {
                let order = self.next_order();
                let sides = edge(style, 1, room) + edge(style, 3, room);
                let inside = Area {
                    x: margins[3] + edge(style, 3, room),
                    w: (width - sides).max(0),
                    under: color::over(style.background, under),
                };
                let start = self.items.len();
                let content = self.cell(b, inside);
                let inner = start..self.items.len();
                self.move_items(&inner, 0, top + above);
                if self.baseline != i32::MIN {
                    self.baseline += top + above;
                }
                let content = match style.height {
                    Size::Px(height) => height,
                    _ => content,
                };
                let area = [margins[3], top, width, above + content + below];
                if style.visible {
                    self.frame(area, style.background, &style.border, order);
                }
                area[3]
            }
        };
        self.waiting = waiting;
        let height = top + height + margins[2];
        let has_line = self.baseline != i32::MIN;
        Placed {
            items: from..self.items.len(),
            width: width + outside,
            height,
            baseline: if has_line { self.baseline } else { height },
        }
    }

    /// The smallest and the widest useful width of a box, with its margins.
    pub(super) fn widths(&mut self, b: &Boxed) -> (i32, i32) {
        if let Some(known) = b.widths.get() {
            return known;
        }
        let style = &b.style;
        let sides: i32 = [1, 3].map(|side| edge(style, side, 0)).iter().sum();
        let margins: i32 = [1, 3].map(|side| style.margin[side].of(0)).iter().sum();
        let (min, max) = match &b.kind {
            Kind::Table(table) => self.table_widths(table, style),
            _ => {
                let (min, max) = match style.width {
                    Size::Px(width) => (width, width),
                    _ => self.content_widths(b),
                };
                (min + sides, max + sides)
            }
        };
        let made = ((min + margins).min(LIMIT), (max + margins).min(LIMIT));
        b.widths.set(Some(made));
        made
    }

    pub(super) fn content_widths(&mut self, b: &Boxed) -> (i32, i32) {
        match &b.kind {
            Kind::Blocks(kids) => kids.iter().fold((0, 0), |(min, max), kid| {
                let (a, b) = self.widths(kid);
                (min.max(a), max.max(b))
            }),
            Kind::Lines(pieces) => self.line_widths(pieces),
            Kind::Table(_) => self.widths(b),
        }
    }

    /// Paints the sign of a list item beside the line with this baseline.
    pub(super) fn sign(&mut self, base: i32) {
        self.baseline = base;
        let Some((sign, style, x, under)) = self.waiting.take() else {
            return;
        };
        if !style.visible || style.font.pixels == 0 {
            return;
        }
        let ascent = self.metrics(&style.font).ascent;
        let offset = ascent * 2 / 3;
        let ink = style.look[0].color;
        let size = (offset + 1) / 2;
        let dot = [
            x - offset - 7,
            base - ascent + 3 * (ascent - offset) / 2,
            size,
            size,
        ];
        let item = match sign {
            Sign::Disc => Item::Dot(dot, ink, true),
            Sign::Circle => Item::Dot(dot, ink, false),
            Sign::Square => Item::Fill(dot, ink),
            Sign::Text(text) => {
                let text = format!("{text}.");
                let width = self.text_width(&style, &text);
                let space = self.text_width(&style, " ");
                Item::Text {
                    x: x - width - space - offset / 2,
                    y: base,
                    width,
                    text,
                    style,
                    under,
                }
            }
        };
        self.items.push((u32::MAX, item));
    }

    fn fill(&mut self, order: u32, area: [i32; 4], color: Rgba) {
        if area[2] > 0 && area[3] > 0 && self.items.len() < MAX_ITEMS {
            self.items.push((order, Item::Fill(area, color)));
        }
    }

    /// Paints the background and the border of a box.
    pub(super) fn frame(&mut self, area: [i32; 4], back: Rgba, border: &[Border; 4], order: u32) {
        let [x, y, w, h] = area;
        if w <= 0 || h <= 0 {
            return;
        }
        if back[3] > 0 {
            self.fill(order, area, back);
        }
        let wide = border.map(|b| b.width);
        for (side, b) in border.iter().enumerate() {
            if b.width == 0 || b.color[3] == 0 {
                continue;
            }
            // How much another side takes from this one at the depth `d` from the outside. They meet
            // in a slanted line. A pixel cut in half goes to the top or else to the upright side.
            let cut = |d: i32, other: usize, gives: bool| {
                let (width, other) = (i64::from(b.width), i64::from(wide[other]));
                let place = (2 * i64::from(d) + 1) * other + width - i64::from(!gives);
                (place / (2 * width)) as i32
            };
            let strip = |d: i32| match side {
                0 | 2 => {
                    let (from, to) = (cut(d, 3, side == 2), cut(d, 1, side == 2));
                    let top = if side == 0 { y + d } else { y + h - 1 - d };
                    [x + from, top, w - from - to, 1]
                }
                _ => {
                    let (from, to) = (cut(d, 0, true), cut(d, 2, false));
                    let left = if side == 3 { x + d } else { x + w - 1 - d };
                    [left, y + from, 1, h - from - to]
                }
            };
            if matches!(b.line, Line::Dotted | Line::Dashed) {
                let area = match side {
                    0 => [x, y, w, b.width],
                    1 => [x + w - b.width, y, b.width, h],
                    2 => [x, y + h - b.width, w, b.width],
                    _ => [x, y, b.width, h],
                };
                self.dashes(area, side % 2 == 0, b, order);
                continue;
            }
            for d in 0..b.width.min(h.max(w)) {
                if let Some(color) = shade(b, side, d) {
                    self.fill(order, strip(d), color);
                }
            }
        }
    }

    /// A dotted or dashed side: the dash is three times as long as the line is wide, and the ends
    /// are filled.
    fn dashes(&mut self, area: [i32; 4], flat: bool, b: &Border, order: u32) {
        let [x, y, w, h] = area;
        let length = if flat { w } else { h };
        let dash = if b.line == Line::Dashed {
            3 * b.width
        } else {
            b.width
        };
        let add = |page: &mut Self, from: i32, len: i32| {
            let area = if flat {
                [x + from, y, len, h]
            } else {
                [x, y + from, w, len]
            };
            page.fill(order, area, b.color);
        };
        if length <= 2 * b.width {
            return add(self, 0, length);
        }
        add(self, 0, b.width);
        add(self, length - b.width, b.width);
        let inner = length - 2 * b.width;
        // The first dash is cut so that the pattern ends about as it starts. Measured for lines
        // of 60 to 83 pixels in all widths up to 4.
        let left = inner % (2 * dash);
        let mut end = match left {
            _ if dash == 1 => 0,
            left if left < dash => (left + dash + 1) / 2,
            left => (left - dash) / 2,
        };
        while end - dash < inner && self.items.len() < MAX_ITEMS {
            let from = (end - dash).max(0);
            add(self, b.width + from, end.min(inner) - from);
            end += 2 * dash;
        }
    }
}

/// The colour of a border `d` pixels from its outside.
fn shade(b: &Border, side: usize, d: i32) -> Option<Rgba> {
    let upper = side == 0 || side == 3;
    let first = d < (b.width + 1) / 2;
    let is_dark = match b.line {
        Line::Inset => upper,
        Line::Outset => !upper,
        Line::Groove => upper == first,
        Line::Ridge => upper != first,
        Line::Double if b.width >= 3 => {
            let third = (b.width + 1) / 3;
            return (d < third || d >= b.width - third).then_some(b.color);
        }
        _ => false,
    };
    Some(if is_dark {
        color::dark(b.color)
    } else {
        b.color
    })
}
