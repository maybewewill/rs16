//! Breaks text into lines like the old browser, in whole pixels.

use std::rc::Rc;

use super::boxes::Piece;
use super::css::{Align, Length, LineHeight, VAlign};
use super::layout::{Area, Item, LIMIT, Layout};
use super::style::Style;

/// What a line is made of.
pub(super) enum What<'a> {
    Word(String),
    /// Spaces that vanish at the ends of a line.
    Space,
    /// Spaces of a `<pre>`.
    Kept(String),
    Tab,
    Break,
    Open,
    Close,
    Atom(&'a super::boxes::Boxed),
}

pub(super) struct Token<'a> {
    pub what: What<'a>,
    pub style: Rc<Style>,
    pub width: i32,
    /// The line may end before this.
    pub breaks: bool,
}

/// Tokens while they are made.
#[derive(Default)]
struct Tokens<'a> {
    out: Vec<Token<'a>>,
    /// The line may end here, after a space.
    pending: bool,
}

impl<'a> Tokens<'a> {
    fn push(&mut self, what: What<'a>, style: &Rc<Style>, width: i32, breaks: bool) {
        // The end of an inline element stays with the text before it.
        let is_close = matches!(what, What::Close);
        let is_space = matches!(what, What::Space | What::Kept(_) | What::Tab);
        let breaks = breaks || (self.pending && !is_close);
        self.pending = (is_space && style.wraps()) || (self.pending && is_close);
        self.out.push(Token {
            what,
            style: style.clone(),
            width,
            breaks: breaks && !is_space,
        });
    }
}

/// Whether a line may end between `ch` and `next`. For the characters of ASCII this is the table of
/// the original's browser (libcef.dll, file offset `0xffe6b0`).
fn breaks_between(before: Option<char>, ch: char, next: char) -> bool {
    const OPENING: &str = "(<[{";
    if ch.is_ascii() && next.is_ascii() {
        return match ch {
            // A minus sign stays with its number.
            '-' if next.is_ascii_digit() => before.is_some_and(|c| c.is_ascii_alphanumeric()),
            '-' => true,
            '?' => !"!\"'),./:;?]}".contains(next),
            _ => "!\"#%&)*+,.:;=>\\]|}~".contains(ch) && OPENING.contains(next),
        };
    }
    let wide = |c: char| matches!(u32::from(c), 0x2e80..=0x9fff | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xff00..=0xffef);
    if "\u{a0}\u{202f}\u{2011}".contains([ch, next]) {
        return false;
    }
    if wide(next) {
        return !"\u{3001}\u{3002}\u{ff0c}\u{ff0e}\u{ff01}\u{ff1f}\u{ff09}\u{300d}".contains(next)
            && !OPENING.contains(ch);
    }
    wide(ch)
        || matches!(ch, '\u{2010}' | '\u{2013}' | '\u{2014}' | '\u{ad}')
        || next == '\u{2014}'
        || (ch.is_alphabetic()
            && "\u{a2}\u{a3}\u{a4}\u{a5}\u{b0}\u{b1}\u{b4}\u{20ac}".contains(next))
}

/// The parts of a word between which a line may end.
fn split_word(word: &str, wraps: bool, out: &mut Vec<(String, bool)>) {
    let mut part = String::new();
    let mut before = None;
    let mut chars = word.chars().peekable();
    let mut first = true;
    while let Some(c) = chars.next() {
        part.push(c);
        let end = match chars.peek() {
            Some(next) => wraps && breaks_between(before, c, *next),
            None => true,
        };
        if end {
            out.push((std::mem::take(&mut part), !first));
            first = false;
        }
        before = Some(c);
    }
}

/// One finished line, before its place is known.
struct Line {
    from: usize,
    to: usize,
    width: i32,
}

impl Layout<'_> {
    pub(super) fn tokens<'a>(&mut self, pieces: &'a [Piece]) -> Vec<Token<'a>> {
        let mut to = Tokens::default();
        for piece in pieces {
            match piece {
                Piece::Break(style) => to.push(What::Break, style, 0, false),
                Piece::Open(style) => {
                    let width = edge(style, 3, self.width) + style.margin[3].of(self.width);
                    to.push(What::Open, style, width, false);
                }
                Piece::Close(style) => {
                    let width = edge(style, 1, self.width) + style.margin[1].of(self.width);
                    to.push(What::Close, style, width, false);
                }
                Piece::Atom(inner) => {
                    let wraps = inner.style.wraps();
                    to.push(What::Atom(inner), &inner.style, 0, wraps);
                    to.pending |= wraps;
                }
                Piece::Text(style, text) => self.text_tokens(style, text, &mut to),
            }
        }
        to.out
    }

    fn text_tokens(&mut self, style: &Rc<Style>, text: &str, to: &mut Tokens<'_>) {
        let space = |c: char| c.is_ascii_whitespace();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let len = rest.find(|c| space(c) != space(first));
            let (run, after) = rest.split_at(len.unwrap_or(rest.len()));
            rest = after;
            if space(first) {
                self.space_tokens(run, style, to);
                continue;
            }
            let mut parts = Vec::new();
            split_word(run, style.wraps(), &mut parts);
            for (word, breaks) in parts {
                let width = self.text_width(style, &word);
                to.push(What::Word(word), style, width, breaks);
            }
        }
    }

    fn space_tokens(&mut self, run: &str, style: &Rc<Style>, to: &mut Tokens<'_>) {
        if !style.keeps_newlines() {
            let width = self.text_width(style, " ");
            return to.push(What::Space, style, width, false);
        }
        for (i, line) in run.split('\n').enumerate() {
            if i > 0 {
                to.push(What::Break, style, 0, false);
            }
            if line.is_empty() {
                continue;
            }
            if !style.keeps_spaces() {
                let width = self.text_width(style, " ");
                to.push(What::Space, style, width, false);
                continue;
            }
            for (i, spaces) in line.split('\t').enumerate() {
                if i > 0 {
                    to.push(What::Tab, style, 0, false);
                }
                if !spaces.is_empty() {
                    let spaces = " ".repeat(spaces.chars().count());
                    let width = self.text_width(style, &spaces);
                    to.push(What::Kept(spaces), style, width, false);
                }
            }
        }
    }

    /// The width of a tab at `x`: it goes to the next eighth column.
    fn tab(&mut self, style: &Style, x: i32) -> i32 {
        let stop = (self.text_width(style, " ") * 8).max(1);
        stop - x.rem_euclid(stop)
    }

    /// The smallest and the widest width of the text.
    pub(super) fn line_widths(&mut self, pieces: &[Piece]) -> (i32, i32) {
        let tokens = self.tokens(pieces);
        let (mut min, mut max) = (0, 0);
        // The part since the last place for a break, and the line, each with its last space.
        let (mut part, mut line, mut space) = (0, 0, 0);
        for token in &tokens {
            if token.breaks {
                min = min.max(part - space);
                part = 0;
            }
            let (least, most) = match &token.what {
                What::Break => {
                    min = min.max(part - space);
                    max = max.max(line - space);
                    (part, line, space) = (0, 0, 0);
                    continue;
                }
                What::Space if space > 0 || line == 0 => continue,
                What::Space => {
                    space = token.width;
                    (token.width, token.width)
                }
                What::Atom(inner) => self.widths(inner),
                What::Tab => {
                    let width = self.tab(&token.style, line);
                    (width, width)
                }
                _ => (token.width, token.width),
            };
            if !matches!(token.what, What::Space | What::Open | What::Close) {
                space = 0;
            }
            part += least;
            line += most;
        }
        (min.max(part - space), max.max(line - space))
    }

    /// Finds the end of the line that starts at `from`.
    fn next_line(&mut self, tokens: &mut [Token<'_>], from: usize, room: i32) -> Line {
        let (mut width, mut space) = (0, 0);
        let mut full = false;
        let mut stop = None;
        let mut at = from;
        while at < tokens.len() {
            if tokens[at].breaks && full {
                stop = Some((at, width - space));
            }
            match tokens[at].what {
                What::Break => {
                    return Line {
                        from,
                        to: at + 1,
                        width: width - space,
                    };
                }
                What::Space if !full || space > 0 => {
                    tokens[at].width = 0;
                    at += 1;
                    continue;
                }
                What::Tab => tokens[at].width = self.tab(&tokens[at].style.clone(), width),
                _ => {}
            }
            let token = &tokens[at];
            let solid = matches!(token.what, What::Word(_) | What::Atom(_));
            if solid
                && width + token.width > room
                && let Some((to, width)) = stop
            {
                return Line { from, to, width };
            }
            width += token.width;
            match token.what {
                What::Space => space = token.width,
                What::Open | What::Close => {}
                _ => {
                    space = 0;
                    full = true;
                }
            }
            at += 1;
        }
        Line {
            from,
            to: at,
            width: width - space,
        }
    }

    /// Paints the lines of a block from `y` on and gives the place below them.
    pub(super) fn lines(&mut self, pieces: &[Piece], block: &Rc<Style>, area: Area, y: i32) -> i32 {
        let mut tokens = self.tokens(pieces);
        let mut atoms = Vec::new();
        for (at, token) in tokens.iter_mut().enumerate() {
            if let What::Atom(inner) = token.what {
                let placed = self.atom(inner, area.w, area.under);
                token.width = placed.width;
                atoms.push((at, placed));
            }
        }
        let mut atoms = atoms.into_iter().peekable();
        let mut y = y;
        let mut from = 0;
        let mut open: Vec<Rc<Style>> = Vec::new();
        let mut indent = block.indent.of(area.w);
        while from < tokens.len() {
            let room = area.w - indent;
            let line = self.next_line(&mut tokens, from, room);
            let free = (room - line.width).max(0);
            let x = area.x
                + indent
                + match block.align {
                    // Half a pixel is rounded up when the text is painted.
                    Align::Center | Align::BoxCenter => (free + 1) / 2,
                    Align::Right | Align::BoxRight => free,
                    Align::Auto | Align::Left | Align::BoxLeft => 0,
                };
            from = line.to;
            let now = &tokens[line.from..line.to];
            let solid = |t: &Token<'_>| !matches!(t.what, What::Space | What::Open | What::Close);
            if !now.iter().any(solid) {
                // Nothing but the ends of inline elements is no line.
                for token in now {
                    match token.what {
                        What::Open => open.push(token.style.clone()),
                        What::Close => drop(open.pop()),
                        _ => {}
                    }
                }
                continue;
            }
            // How far the line goes up and down from its baseline.
            let (mut up, mut down) = (i32::MIN, i32::MIN);
            let mut grow = |a: i32, d: i32| {
                up = up.max(a);
                down = down.max(d);
            };
            let mut inside = open.clone();
            let mut boxes = Vec::new();
            for (i, token) in now.iter().enumerate() {
                match &token.what {
                    What::Open => {
                        inside.push(token.style.clone());
                        if !self.quirks {
                            let (a, d) = self.line_height(&token.style);
                            let shift = self.shift(&inside, block);
                            grow(a - shift, d + shift);
                        }
                    }
                    What::Close => drop(inside.pop()),
                    What::Atom(_) => {
                        let at = line.from + i;
                        if let Some((_, placed)) = atoms.next_if(|(have, _)| *have == at) {
                            let shift = self.shift(&inside, block);
                            let up = match token.style.valign {
                                VAlign::Middle => {
                                    (placed.height + self.metrics(&block.font).ascent / 2) / 2
                                }
                                _ => placed.baseline,
                            };
                            grow(up - shift, placed.height - up + shift);
                            boxes.push((placed, up - shift));
                        }
                    }
                    What::Space if token.width == 0 => {}
                    _ => {
                        let (a, d) = self.line_height(&token.style);
                        let shift = self.shift(&inside, block);
                        grow(a - shift, d + shift);
                    }
                }
            }
            // The line of an old page is only as high as the text that is in it.
            if !self.quirks {
                let (a, d) = self.line_height(block);
                grow(a, d);
            }
            let (up, down) = (up.max(-LIMIT), down.max(-LIMIT));
            let base = y + up;
            self.sign(base);
            self.paint_line(
                now, block, x, base, &mut open, boxes, area.under, line.width,
            );
            y = base + down;
            indent = 0;
        }
        y
    }

    /// How far below the baseline of the block the text of the innermost element stands.
    fn shift(&self, inside: &[Rc<Style>], block: &Rc<Style>) -> i32 {
        let mut shift = 0;
        for (i, style) in inside.iter().enumerate() {
            let parent = i.checked_sub(1).map_or(block, |at| &inside[at]);
            let size = parent.font.pixels as i32;
            shift += match style.valign {
                VAlign::Sub => size / 5 + 1,
                VAlign::Super => -(size / 3 + 1),
                _ => 0,
            };
        }
        shift
    }

    /// The ascent and the descent of a line with this text.
    pub(super) fn line_height(&mut self, style: &Style) -> (i32, i32) {
        let m = self.metrics(&style.font);
        let height = match style.line_height {
            LineHeight::Normal => m.ascent + m.descent + m.lead,
            LineHeight::Factor(f) => (style.font.pixels as f32 * f).min(100_000.0) as i32,
            LineHeight::Length(Length::Px(v)) => v as i32,
            LineHeight::Length(_) => 0,
        };
        let up = m.ascent + (height - m.ascent - m.descent) / 2;
        (up, height - up)
    }

    #[expect(clippy::too_many_arguments)]
    fn paint_line(
        &mut self,
        tokens: &[Token<'_>],
        block: &Rc<Style>,
        x: i32,
        base: i32,
        open: &mut Vec<Rc<Style>>,
        boxes: Vec<(super::layout::Placed, i32)>,
        under: super::color::Rgba,
        width: i32,
    ) {
        let end = x + width;
        let mut x = x;
        let mut boxes = boxes.into_iter();
        // The boxes of the open inline elements: where they start on this line, and whether that is
        // their real start.
        let mut starts: Vec<(i32, bool, u32)> = Vec::new();
        for _ in open.iter() {
            starts.push((x, false, self.next_order()));
        }
        for token in tokens {
            match &token.what {
                What::Open => {
                    let order = self.next_order();
                    let margin = token.style.margin[3].of(self.width);
                    starts.push((x + margin, true, order));
                    open.push(token.style.clone());
                }
                What::Close => {
                    if let (Some(style), Some((from, first, order))) = (open.pop(), starts.pop()) {
                        let to = x + edge(&style, 1, self.width);
                        let shift = self.shift_of(open, &style, block);
                        self.inline_box(&style, from, to, base + shift, [first, true], order);
                    }
                }
                What::Atom(_) => {
                    if let Some((placed, up)) = boxes.next() {
                        self.move_items(&placed.items, x, base - up);
                    }
                }
                What::Word(text) | What::Kept(text) => {
                    let shift = self.shift(open, block);
                    self.text(
                        &token.style,
                        text,
                        [x, base + shift],
                        token.width,
                        under,
                        open,
                    );
                }
                What::Space if token.width > 0 && x < end => {
                    let shift = self.shift(open, block);
                    self.text(
                        &token.style,
                        " ",
                        [x, base + shift],
                        token.width,
                        under,
                        open,
                    );
                }
                _ => {}
            }
            x += token.width;
        }
        let x = x.min(end);
        for at in (0..open.len()).rev() {
            let style = open[at].clone();
            let Some((from, first, order)) = starts.pop() else {
                break;
            };
            let shift = self.shift(&open[..=at], block);
            self.inline_box(&style, from, x, base + shift, [first, false], order);
        }
    }

    fn shift_of(&self, outer: &[Rc<Style>], style: &Rc<Style>, block: &Rc<Style>) -> i32 {
        let mut inside = outer.to_vec();
        inside.push(style.clone());
        self.shift(&inside, block)
    }

    /// Background and border of an inline element on one line.
    fn inline_box(
        &mut self,
        style: &Rc<Style>,
        from: i32,
        to: i32,
        base: i32,
        ends: [bool; 2],
        order: u32,
    ) {
        let none = style.border.iter().all(|b| b.width == 0);
        if to <= from || (none && style.background[3] == 0) || !style.visible {
            return;
        }
        let m = self.metrics(&style.font);
        let top = base - m.ascent - edge(style, 0, self.width);
        let bottom = base + m.descent + edge(style, 2, self.width);
        let mut border = style.border;
        border[3].width *= i32::from(ends[0]);
        border[1].width *= i32::from(ends[1]);
        let area = [from, top, to - from, bottom - top];
        self.frame(area, style.background, &border, order);
    }

    fn text(
        &mut self,
        style: &Rc<Style>,
        text: &str,
        [x, y]: [i32; 2],
        width: i32,
        under: super::color::Rgba,
        open: &[Rc<Style>],
    ) {
        if !style.visible || style.font.pixels == 0 {
            return;
        }
        let mut under = under;
        for outer in open {
            under = super::color::over(outer.background, under);
        }
        // Text of the same look goes on in one piece, and a line below it, too.
        self.items.push((
            u32::MAX,
            Item::Text {
                x,
                y,
                width,
                text: text.to_string(),
                style: style.clone(),
                under,
            },
        ));
    }
}

/// Border and padding of one side.
pub(super) fn edge(style: &Style, side: usize, width: i32) -> i32 {
    style.border[side].width + style.padding[side].of(width)
}
