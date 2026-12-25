//! The text of the console, broken into lines like the original's `vgui2::RichText`
//! (GameUI.dll 0x100a7d78).

use std::ops::Range;

use cs_cvar::{CVarRegistry, LogLevel};

use crate::ui::vgui2::scroll_bar::ScrollRange;

/// A longer text loses its first half (0x1005fe30).
const MAX_CHARS: usize = 65536;

/// From the edge of the panel to the text.
pub(super) const INDENT: f32 = 3.0;

/// How far the text was broken into lines (0x1005ef40). The word that would cross the edge starts
/// the next line; its letters before the edge do not count for the width of that line.
#[derive(Debug, Clone, Copy)]
struct Wrap {
    at: usize,
    x: f32,
    line_start: bool,
    in_word: bool,
    word_start: usize,
    /// The word is the first one of its line.
    word_first: bool,
}

impl Default for Wrap {
    fn default() -> Self {
        Self {
            at: 0,
            x: INDENT,
            line_start: true,
            in_word: false,
            word_start: 0,
            word_first: true,
        }
    }
}

/// A piece of a line in one colour.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub text: String,
    pub selected: bool,
    /// `Con_DPrintf` printed it.
    pub developer: bool,
}

#[derive(Default)]
pub(super) struct ConsoleText {
    chars: Vec<char>,
    /// Where the texts of `Con_DPrintf` are.
    developer: Vec<Range<usize>>,
    /// Where the second line and those after it begin.
    breaks: Vec<usize>,
    wrap: Wrap,
    /// The width and the font the lines were broken for.
    shape: (f32, f32),
    /// What of the log is in the text.
    seen: u64,
    clears: u64,
    /// The first line in sight.
    pub first: usize,
    /// Lines that fit into the panel.
    page: usize,
    /// Where a selection began and where it ends.
    selected: Option<(usize, usize)>,
    /// A double click made it: the pointer does not change it before the next press.
    word: bool,
}

impl ConsoleText {
    pub fn lines(&self) -> usize {
        self.breaks.len() + 1
    }

    pub fn range(&self) -> ScrollRange {
        ScrollRange {
            first: self.first,
            page: self.page,
            all: self.lines(),
        }
    }

    /// Takes over what was printed. A view at the end stays there, any other one stays put
    /// (0x1005d6e0).
    pub fn follow(&mut self, cvars: &CVarRegistry) {
        if self.clears != cvars.log_clears() {
            *self = Self {
                shape: self.shape,
                page: self.page,
                clears: cvars.log_clears(),
                ..Self::default()
            };
        }
        if self.seen == cvars.log_count() {
            return;
        }
        for line in cvars.log_since(self.seen) {
            let from = self.chars.len();
            self.chars.extend(line.text.chars());
            if line.level == LogLevel::Developer {
                self.developer.push(from..self.chars.len());
            }
            if !line.open {
                self.chars.push('\n');
            }
        }
        self.seen = cvars.log_count();
        while self.chars.len() > MAX_CHARS {
            const LOST: usize = MAX_CHARS / 2;
            self.chars.drain(..LOST);
            self.developer.retain_mut(|text| {
                *text = text.start.saturating_sub(LOST)..text.end.saturating_sub(LOST);
                text.start < text.end
            });
            self.selected = None;
            self.break_again();
        }
    }

    fn break_again(&mut self) {
        self.breaks.clear();
        self.wrap = Wrap::default();
    }

    /// Breaks the text for a panel with `page` lines of `width` pixels. `font` is a number that
    /// changes with the font, `advance` the width of a letter in it.
    pub fn lay_out(
        &mut self,
        width: f32,
        page: usize,
        font: f32,
        mut advance: impl FnMut(char) -> f32,
    ) {
        let at_end = self.first >= self.range().end();
        if self.shape != (width, font) {
            self.shape = (width, font);
            self.break_again();
        }
        self.page = page;
        let w = &mut self.wrap;
        if w.at == 0 && matches!(self.chars.first(), Some('\n' | '\r')) {
            w.at = 1;
        }
        while let Some(&c) = self.chars.get(w.at) {
            let newline = matches!(c, '\n' | '\r');
            if c.is_whitespace() {
                w.in_word = false;
            } else if !w.in_word {
                w.word_start = w.at;
                w.in_word = true;
                w.word_first = w.line_start;
            }
            let wide = advance(c);
            if !c.is_control() {
                w.line_start = false;
            }
            if newline || w.x + wide >= width {
                w.x = INDENT;
                w.line_start = true;
                w.in_word = false;
                if !newline && !w.word_first && !c.is_whitespace() {
                    w.at = w.word_start;
                }
                self.breaks.push(w.at);
            }
            w.at += 1;
            w.x += wide;
        }
        let end = self.range().end();
        self.first = if at_end { end } else { self.first.min(end) };
    }

    pub fn show_end(&mut self) {
        self.first = usize::MAX;
    }

    /// Where the text of `line` begins and ends.
    fn span(&self, line: usize) -> (usize, usize) {
        let start = line.checked_sub(1).map_or(0, |i| self.breaks[i]);
        let end = self.breaks.get(line).copied();
        (start, end.unwrap_or(self.chars.len()))
    }

    /// The parts of `line` that are drawn.
    pub fn parts(&self, line: usize) -> Vec<Part> {
        let (start, end) = self.span(line);
        let (from, to) = self.selection().unwrap_or((start, start));
        let mut cuts = vec![start, from.clamp(start, end), to.clamp(start, end), end];
        let first = self.developer.partition_point(|text| text.end <= start);
        let developer = self.developer[first..].iter();
        let developer: Vec<_> = developer.take_while(|text| text.start < end).collect();
        for text in &developer {
            cuts.extend([text.start.max(start), text.end.min(end)]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let part = |cut: &[usize]| {
            let chars = self.chars[cut[0]..cut[1]].iter();
            Part {
                text: chars.filter(|c| !c.is_control()).collect(),
                selected: (from..to).contains(&cut[0]),
                developer: developer.iter().any(|text| text.contains(&cut[0])),
            }
        };
        cuts.windows(2).map(part).collect()
    }

    /// The place in the text under a point of the panel (0x1005ec20): the right half of a letter
    /// belongs to the next one.
    fn place(&self, x: f32, line: usize, mut advance: impl FnMut(char) -> f32) -> usize {
        if line >= self.lines() {
            return self.chars.len();
        }
        let (start, end) = self.span(line);
        let mut left = INDENT;
        for (at, &c) in (start..).zip(&self.chars[start..end]) {
            // A line end at the start of the line counts here, though it takes no room.
            let wide = advance(c);
            if x < left + wide * 0.5 {
                return at;
            }
            left += wide;
        }
        end
    }

    /// The pointer went down (`fresh`) or moved while it is down.
    pub fn select(&mut self, x: f32, line: usize, fresh: bool, advance: impl FnMut(char) -> f32) {
        let at = self.place(x, line, advance);
        match &mut self.selected {
            Some((_, to)) if !fresh => {
                if !self.word {
                    *to = at;
                }
            }
            selected => {
                *selected = Some((at, at));
                self.word = false;
            }
        }
    }

    /// A double click takes the word (0x1005deb0).
    pub fn select_word(&mut self, x: f32, line: usize, advance: impl FnMut(char) -> f32) {
        let at = self.place(x, line, advance);
        let blank = |c: &char| c.is_whitespace();
        let start = self.chars[..at]
            .iter()
            .rposition(blank)
            .map_or(0, |i| i + 1);
        let len = self.chars[at..].iter().position(blank);
        let end = len.map_or(self.chars.len(), |len| at + len);
        self.selected = Some((start, end));
        self.word = true;
    }

    pub fn select_all(&mut self) {
        self.selected = Some((0, self.chars.len()));
    }

    fn selection(&self) -> Option<(usize, usize)> {
        let (a, b) = self.selected?;
        (a != b).then_some((a.min(b), a.max(b)))
    }

    /// What goes to the clipboard (0x1005c690).
    pub fn copied(&self) -> Option<String> {
        let (from, to) = self.selection()?;
        let text: String = self.chars[from..to].iter().collect();
        Some(text.replace('\n', "\r\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter is ten wide.
    fn ten(_: char) -> f32 {
        10.0
    }

    fn shown(text: &ConsoleText) -> Vec<String> {
        let line = |i| -> String { text.parts(i).into_iter().map(|part| part.text).collect() };
        (0..text.lines()).map(line).collect()
    }

    fn printed(prints: &[&str], width: f32, page: usize) -> ConsoleText {
        let mut cvars = CVarRegistry::new_empty();
        prints.iter().for_each(|p| cvars.print(p));
        let mut text = ConsoleText::default();
        text.follow(&cvars);
        text.lay_out(width, page, 1.0, ten);
        text
    }

    #[test]
    fn prints_without_a_line_end_run_together() {
        let text = printed(&["a joined", "b joined", "c\nd\n"], 500.0, 9);
        assert_eq!(shown(&text), ["a joinedb joinedc", "d", ""]);
    }

    #[test]
    fn texts_for_developers_are_parts_of_their_own() {
        let mut cvars = CVarRegistry::new_with_defaults();
        let mut text = ConsoleText::default();
        let parts = |cvars: &CVarRegistry, text: &mut ConsoleText, line: usize| {
            text.follow(cvars);
            text.lay_out(500.0, 9, 1.0, ten);
            let parts = text.parts(line).into_iter();
            parts
                .map(|part| (part.text, part.selected, part.developer))
                .collect::<Vec<_>>()
        };
        let of = |text: &str, selected, developer| (text.to_string(), selected, developer);
        cvars.developer("unseen");
        cvars.set("developer", "1");
        cvars.print("one ");
        cvars.developer("execing");
        cvars.info("two");
        assert_eq!(
            parts(&cvars, &mut text, 0),
            [of("one ", false, false), of("execing", false, true)]
        );
        assert_eq!(parts(&cvars, &mut text, 1), [of("two", false, false)]);
        text.selected = Some((2, 6));
        assert_eq!(
            parts(&cvars, &mut text, 0)[..4],
            [
                of("on", false, false),
                of("e ", true, false),
                of("ex", true, true),
                of("ecing", false, true)
            ]
        );
        // The first half of a too long text goes, the marks go with their letters.
        cvars.info("x".repeat(MAX_CHARS));
        cvars.developer("late");
        let _ = parts(&cvars, &mut text, 0);
        let late = text.lines() - 2;
        assert_eq!(text.developer.len(), 1);
        let late = parts(&cvars, &mut text, late).pop();
        assert_eq!(late, Some(of("late", false, true)));
    }

    #[test]
    fn a_word_that_crosses_the_edge_starts_the_next_line() {
        // 3 + 7 * 10 reaches 73: "one two" fits, the next blank does not.
        assert_eq!(
            shown(&printed(&["one two three"], 74.0, 9)),
            ["one two", " three"]
        );
        assert_eq!(
            shown(&printed(&["one twofour"], 74.0, 9)),
            ["one ", "twofour"]
        );
        // A word alone in its line breaks at the edge.
        assert_eq!(
            shown(&printed(&["abcdefghijk"], 74.0, 9)),
            ["abcdefg", "hijk"]
        );
    }

    #[test]
    fn breaking_goes_on_where_it_stopped() {
        let whole = "a list of words and\nanother longline ofwords to break somewhere\n\nend";
        let at_once = shown(&printed(&[whole], 90.0, 9));
        let mut cvars = CVarRegistry::new_empty();
        let mut text = ConsoleText::default();
        for piece in whole.split_inclusive(|c| "aeo\n".contains(c)) {
            cvars.print(piece);
            text.follow(&cvars);
            text.lay_out(90.0, 9, 1.0, ten);
        }
        assert_eq!(shown(&text), at_once);
        text.lay_out(200.0, 9, 1.0, ten);
        text.lay_out(90.0, 9, 1.0, ten);
        assert_eq!(shown(&text), at_once);
    }

    #[test]
    fn only_a_view_at_the_end_follows_new_lines() {
        let mut cvars = CVarRegistry::new_empty();
        let mut text = ConsoleText::default();
        let mut add = |text: &mut ConsoleText, lines: usize| {
            (0..lines).for_each(|_| cvars.info("x"));
            text.follow(&cvars);
            text.lay_out(500.0, 4, 1.0, ten);
        };
        add(&mut text, 2);
        assert_eq!((text.first, text.lines()), (0, 3));
        // The empty line after the last line end counts.
        add(&mut text, 8);
        assert_eq!((text.first, text.lines()), (7, 11));
        text.first = 5;
        add(&mut text, 3);
        assert_eq!(text.first, 5);
        text.show_end();
        add(&mut text, 0);
        assert_eq!(text.first, 10);
    }

    #[test]
    fn clear_empties_it_and_a_long_text_loses_its_first_half() {
        let mut cvars = CVarRegistry::new_empty();
        let mut text = ConsoleText::default();
        for _ in 0..1000 {
            cvars.info("y".repeat(65));
        }
        text.follow(&cvars);
        text.lay_out(5000.0, 9, 1.0, ten);
        assert_eq!(text.chars.len(), 66000 - 32768);
        cvars.execute_script("clear");
        cvars.info("new");
        text.follow(&cvars);
        text.lay_out(5000.0, 9, 1.0, ten);
        assert_eq!(shown(&text), ["new", ""]);
        assert_eq!(text.first, 0);
    }

    #[test]
    fn a_selection_is_copied_with_the_line_ends_of_the_clipboard() {
        let mut text = printed(&["one two\nthree\n"], 500.0, 9);
        assert_eq!(text.copied(), None);
        // From the right half of the "o" to the left half of the "h", behind the line end.
        text.select(9.0, 0, true, ten);
        text.select(24.0, 1, false, ten);
        assert_eq!(text.copied().as_deref(), Some("ne two\r\nt"));
        let part = |text: &str, selected| Part {
            text: text.to_string(),
            selected,
            developer: false,
        };
        assert_eq!(text.parts(0)[1], part("ne two", true));
        text.select_word(50.0, 0, ten);
        assert_eq!(text.copied().as_deref(), Some("two"));
        text.select_all();
        assert_eq!(text.copied().as_deref(), Some("one two\r\nthree\r\n"));
        text.select(0.0, 0, true, ten);
        assert_eq!(text.copied(), None);
    }
}
