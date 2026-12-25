//! Style sheets of a page: the properties that the pages of game servers use. Nothing here loads
//! anything: an `@import` or an `url()` is passed over.

use std::sync::Arc;

use super::color::{self, Rgba};

const MAX_NUMBER: f32 = 100_000.0;

/// A length as it is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Length {
    Auto,
    Px(f32),
    Em(f32),
    /// An `em` of the browser's own sheet that is dropped at the edge of a cell or the page.
    Quirk(f32),
    Percent(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Align {
    /// Left, unless the cell is a heading.
    Auto,
    Left,
    Center,
    Right,
    /// The `align` of a tag and `<center>`: they move the boxes inside, too.
    BoxLeft,
    BoxCenter,
    BoxRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
    Sub,
    Super,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Space {
    Normal,
    Pre,
    NoWrap,
    PreWrap,
    PreLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Display {
    None,
    Inline,
    InlineBlock,
    Block,
    ListItem,
    Table,
    /// The rows, cells and so on of a table.
    TablePart,
}

/// In the order in which one border of a collapsed table beats the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Line {
    None,
    Hidden,
    Inset,
    Groove,
    Outset,
    Ridge,
    Dotted,
    Dashed,
    Solid,
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Marker {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum FontSize {
    /// `xx-small` is 0, `medium` 3 and `-webkit-xxx-large` 7.
    Keyword(u8),
    Larger,
    Smaller,
    Length(Length),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LineHeight {
    Normal,
    Factor(f32),
    Length(Length),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    None,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Lines {
    pub under: bool,
    pub through: bool,
    pub over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Paint {
    Is(Rgba),
    /// `currentColor`.
    Text,
    /// The colour of the text of the page.
    Page,
    Inherit,
}

/// The properties that take `inherit` here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Inherit {
    Align,
    VAlign,
    Families,
    FontSize,
    LineHeight,
    Bold,
    Italic,
    Space,
    Background,
}

/// One property. Sides count from the top clockwise.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Decl {
    Color(Paint),
    Background(Rgba),
    FontSize(FontSize),
    Families(Arc<[String]>),
    Bold(bool),
    Italic(bool),
    LineHeight(LineHeight),
    Align(Align),
    VAlign(VAlign),
    Space(Space),
    Margin(usize, Length),
    Padding(usize, Length),
    BorderWidth(usize, Length),
    BorderStyle(usize, Line),
    BorderColor(usize, Paint),
    Width(Length),
    MinWidth(Length),
    /// `nowrap` in a cell that has a width: with its border it is no smaller than this.
    LeastWidth(i32),
    MaxWidth(Length),
    Height(Length),
    Lines(Lines),
    LetterSpacing(Length),
    Indent(Length),
    Case(Case),
    Display(Display),
    Marker(Marker),
    Collapse(bool),
    Spacing(Length, Length),
    Visible(bool),
    Inherit(Inherit),
}

impl Decl {
    /// What the lengths in `em` of the other properties build on.
    pub(super) fn is_font(&self) -> bool {
        use Inherit as I;
        matches!(
            self,
            Self::FontSize(_)
                | Self::Families(_)
                | Self::Bold(_)
                | Self::Italic(_)
                | Self::Inherit(I::Families | I::FontSize | I::Bold | I::Italic)
        )
    }
}

/// The number that is the whole of `text`. No exponent and no `inf`: pages are not to be trusted.
pub(super) fn number(text: &str) -> Option<f32> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if !plain || !digits.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: f32 = text.parse().ok()?;
    Some(value.clamp(-MAX_NUMBER, MAX_NUMBER))
}

fn length(text: &str, quirks: bool) -> Option<Length> {
    let text = text.to_ascii_lowercase();
    if text == "auto" {
        return Some(Length::Auto);
    }
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    let value = number(&text[..text.len() - unit.len()])?;
    Some(match unit {
        "px" => Length::Px(value),
        "" if quirks || value == 0.0 => Length::Px(value),
        "%" => Length::Percent(value),
        "em" => Length::Em(value),
        "qem" => Length::Quirk(value),
        "ex" => Length::Em(value * 0.5),
        "rem" => Length::Px(value * 16.0),
        "pt" => Length::Px(value * 4.0 / 3.0),
        "pc" => Length::Px(value * 16.0),
        "in" => Length::Px(value * 96.0),
        "cm" => Length::Px(value * 96.0 / 2.54),
        "mm" => Length::Px(value * 96.0 / 25.4),
        _ => return None,
    })
}

/// The words of a value; brackets and quotes keep theirs together.
fn words(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut from) = (0usize, None, None);
    for (at, c) in value.char_indices() {
        let apart = depth == 0 && quote.is_none() && c.is_whitespace();
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            _ => {}
        }
        match (apart, from) {
            (true, Some(start)) => {
                out.push(&value[start..at]);
                from = None;
            }
            (false, None) => from = Some(at),
            _ => {}
        }
    }
    out.extend(from.map(|start| &value[start..]));
    out
}

/// One to four values for the sides.
fn sides<T: Copy>(value: &str, parse: impl Fn(&str) -> Option<T>) -> Option<[T; 4]> {
    let all: Vec<T> = words(value).into_iter().map(parse).collect::<Option<_>>()?;
    match all[..] {
        [a] => Some([a; 4]),
        [a, b] => Some([a, b, a, b]),
        [a, b, c] => Some([a, b, c, b]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

pub(super) fn families(value: &str) -> Arc<[String]> {
    value
        .split(',')
        .map(|name| {
            let name = name.trim().trim_matches(['"', '\'']);
            name.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .map(|name| name.to_ascii_lowercase())
        .filter(|name| !name.is_empty() && name.len() <= 64)
        .take(8)
        .collect()
}

fn font_size(value: &str, quirks: bool) -> Option<FontSize> {
    const KEYWORDS: [&str; 8] = [
        "xx-small",
        "x-small",
        "small",
        "medium",
        "large",
        "x-large",
        "xx-large",
        "-webkit-xxx-large",
    ];
    if let Some(at) = KEYWORDS.iter().position(|k| value.eq_ignore_ascii_case(k)) {
        return Some(FontSize::Keyword(at as u8));
    }
    match value.to_ascii_lowercase().as_str() {
        "larger" => Some(FontSize::Larger),
        "smaller" => Some(FontSize::Smaller),
        _ => match length(value, quirks)? {
            Length::Auto => None,
            Length::Px(v) | Length::Em(v) | Length::Percent(v) if v < 0.0 => None,
            size => Some(FontSize::Length(size)),
        },
    }
}

fn line_height(value: &str) -> Option<LineHeight> {
    if value.eq_ignore_ascii_case("normal") {
        return Some(LineHeight::Normal);
    }
    if let Some(factor) = number(value) {
        return (factor >= 0.0).then_some(LineHeight::Factor(factor));
    }
    match length(value, false)? {
        Length::Px(v) | Length::Em(v) | Length::Percent(v) if v < 0.0 => None,
        Length::Auto => None,
        size => Some(LineHeight::Length(size)),
    }
}

fn weight(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        other => number(other).map(|w| w >= 600.0),
    }
}

fn line(value: &str) -> Option<Line> {
    Some(match value.to_ascii_lowercase().as_str() {
        "none" => Line::None,
        "hidden" => Line::Hidden,
        "inset" => Line::Inset,
        "groove" => Line::Groove,
        "outset" => Line::Outset,
        "ridge" => Line::Ridge,
        "dotted" => Line::Dotted,
        "dashed" => Line::Dashed,
        "solid" => Line::Solid,
        "double" => Line::Double,
        _ => return None,
    })
}

fn border_width(value: &str, quirks: bool) -> Option<Length> {
    match value.to_ascii_lowercase().as_str() {
        "thin" => Some(Length::Px(1.0)),
        "medium" => Some(Length::Px(3.0)),
        "thick" => Some(Length::Px(5.0)),
        _ => match length(value, quirks)? {
            Length::Auto | Length::Percent(_) => None,
            Length::Px(v) | Length::Em(v) if v < 0.0 => None,
            width => Some(width),
        },
    }
}

fn paint(value: &str, quirks: bool) -> Option<Paint> {
    match value.to_ascii_lowercase().as_str() {
        "currentcolor" => Some(Paint::Text),
        "-webkit-text" => Some(Paint::Page),
        "inherit" => Some(Paint::Inherit),
        _ => color::css(value, quirks).map(Paint::Is),
    }
}

pub(super) fn marker(value: &str) -> Option<Marker> {
    Some(match value.to_ascii_lowercase().as_str() {
        "none" => Marker::None,
        "disc" => Marker::Disc,
        "circle" => Marker::Circle,
        "square" => Marker::Square,
        "decimal" => Marker::Decimal,
        "lower-alpha" | "lower-latin" => Marker::LowerAlpha,
        "upper-alpha" | "upper-latin" => Marker::UpperAlpha,
        "lower-roman" => Marker::LowerRoman,
        "upper-roman" => Marker::UpperRoman,
        _ => return None,
    })
}

/// `border` or one of its sides.
fn border(value: &str, sides: &[usize], quirks: bool, out: &mut Vec<Decl>) -> Option<()> {
    let (mut width, mut style, mut color) = (None, None, None);
    for word in words(value) {
        if let Some(w) = border_width(word, quirks) {
            width = Some(w);
        } else if let Some(s) = line(word) {
            style = Some(s);
        } else {
            color = Some(paint(word, quirks)?);
        }
    }
    for &side in sides {
        out.push(Decl::BorderWidth(side, width.unwrap_or(Length::Px(3.0))));
        out.push(Decl::BorderStyle(side, style.unwrap_or(Line::None)));
        out.push(Decl::BorderColor(side, color.unwrap_or(Paint::Text)));
    }
    Some(())
}

/// `font: bold 12px/14px Tahoma, Arial`.
fn font(value: &str, quirks: bool, out: &mut Vec<Decl>) -> Option<()> {
    let (mut bold, mut italic) = (false, false);
    let mut rest = value.trim();
    loop {
        let end = rest.find(char::is_whitespace)?;
        let (word, after) = (&rest[..end], rest[end..].trim_start());
        let (size, height) = match word.split_once('/') {
            Some((size, height)) => (size, Some(height)),
            None => (word, None),
        };
        // `font: 700 12px`: a weight is no size.
        let is_weight = number(word).is_some_and(|w| w >= 100.0);
        if let Some(size) = font_size(size, quirks).filter(|_| !is_weight) {
            let height = match height {
                Some(height) => line_height(height)?,
                None => LineHeight::Normal,
            };
            let families = families(after);
            if families.is_empty() {
                return None;
            }
            out.push(Decl::Bold(bold));
            out.push(Decl::Italic(italic));
            out.push(Decl::FontSize(size));
            out.push(Decl::LineHeight(height));
            out.push(Decl::Families(families));
            return Some(());
        }
        match word.to_ascii_lowercase().as_str() {
            "normal" | "small-caps" => {}
            "italic" | "oblique" => italic = true,
            other => bold = weight(other)?,
        }
        rest = after;
    }
}

fn inherit(name: &str) -> Option<Decl> {
    Some(Decl::Inherit(match name {
        "text-align" => Inherit::Align,
        "vertical-align" => Inherit::VAlign,
        "font-family" => Inherit::Families,
        "font-size" => Inherit::FontSize,
        "line-height" => Inherit::LineHeight,
        "font-weight" => Inherit::Bold,
        "font-style" => Inherit::Italic,
        "white-space" => Inherit::Space,
        "background" | "background-color" => Inherit::Background,
        _ => return None,
    }))
}

const ALL_SIDES: [usize; 4] = [0, 1, 2, 3];
const SIDE_NAMES: [&str; 4] = ["top", "right", "bottom", "left"];

/// The properties whose name has a side or that take several values.
fn box_property(name: &str, value: &str, quirks: bool, out: &mut Vec<Decl>) -> Option<()> {
    let side = |rest: &str| SIDE_NAMES.iter().position(|s| *s == rest);
    let len = |v: &str| length(v, quirks);
    let padding = |v: &str| {
        len(v).filter(|l| {
            !matches!(l, Length::Auto)
                && !matches!(l, Length::Px(v) | Length::Em(v) | Length::Percent(v) if *v < 0.0)
        })
    };
    if let Some(rest) = name.strip_prefix("margin") {
        match rest.strip_prefix('-') {
            Some(rest) => out.push(Decl::Margin(side(rest)?, len(value)?)),
            None => {
                let all = sides(value, len)?;
                out.extend(ALL_SIDES.map(|s| Decl::Margin(s, all[s])));
            }
        }
        return Some(());
    }
    if let Some(rest) = name.strip_prefix("padding") {
        match rest.strip_prefix('-') {
            Some(rest) => out.push(Decl::Padding(side(rest)?, padding(value)?)),
            None => {
                let all = sides(value, padding)?;
                out.extend(ALL_SIDES.map(|s| Decl::Padding(s, all[s])));
            }
        }
        return Some(());
    }
    let rest = name.strip_prefix("border")?;
    match rest.strip_prefix('-') {
        None => border(value, &ALL_SIDES, quirks, out)?,
        Some("width") => {
            let all = sides(value, |v| border_width(v, quirks))?;
            out.extend(ALL_SIDES.map(|s| Decl::BorderWidth(s, all[s])));
        }
        Some("style") => {
            let all = sides(value, line)?;
            out.extend(ALL_SIDES.map(|s| Decl::BorderStyle(s, all[s])));
        }
        Some("color") => {
            let all = sides(value, |v| paint(v, quirks))?;
            out.extend(ALL_SIDES.map(|s| Decl::BorderColor(s, all[s])));
        }
        Some("collapse") => match value.to_ascii_lowercase().as_str() {
            "collapse" => out.push(Decl::Collapse(true)),
            "separate" => out.push(Decl::Collapse(false)),
            _ => return None,
        },
        Some("spacing") => match words(value)[..] {
            [both] => out.push(Decl::Spacing(padding(both)?, padding(both)?)),
            [x, y] => out.push(Decl::Spacing(padding(x)?, padding(y)?)),
            _ => return None,
        },
        Some(rest) => match rest.split_once('-') {
            None => border(value, &[side(rest)?], quirks, out)?,
            Some((s, "width")) => {
                out.push(Decl::BorderWidth(side(s)?, border_width(value, quirks)?));
            }
            Some((s, "style")) => out.push(Decl::BorderStyle(side(s)?, line(value)?)),
            Some((s, "color")) => out.push(Decl::BorderColor(side(s)?, paint(value, quirks)?)),
            _ => return None,
        },
    }
    Some(())
}

fn align(value: &str) -> Option<Align> {
    Some(match value {
        "left" | "start" | "justify" => Align::Left,
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "-webkit-auto" => Align::Auto,
        "-webkit-center" => Align::BoxCenter,
        _ => return None,
    })
}

/// Adds what `name: value` sets; an unknown or a wrong one sets nothing.
fn property(name: &str, value: &str, quirks: bool, out: &mut Vec<Decl>) -> Option<()> {
    let lower = value.to_ascii_lowercase();
    if lower == "inherit"
        && let Some(decl) = inherit(name)
    {
        out.push(decl);
        return Some(());
    }
    let size = |v: &str| {
        let len = if v == "none" {
            Some(Length::Auto)
        } else {
            length(v, quirks)
        };
        len.filter(|l| !matches!(l, Length::Px(v) | Length::Em(v) | Length::Percent(v) if *v < 0.0))
    };
    out.push(match name {
        "color" => Decl::Color(paint(value, quirks)?),
        "background-color" => Decl::Background(color::css(value, quirks)?),
        "background" => {
            let color = words(value).into_iter();
            let color = color.filter_map(|w| color::css(w, quirks)).next();
            Decl::Background(color.unwrap_or([0; 4]))
        }
        "font" => return font(value, quirks, out),
        "font-family" => Decl::Families(Some(families(value)).filter(|f| !f.is_empty())?),
        "font-size" => Decl::FontSize(font_size(value, quirks)?),
        "font-weight" => Decl::Bold(weight(value)?),
        "font-style" => match lower.as_str() {
            "italic" | "oblique" => Decl::Italic(true),
            "normal" => Decl::Italic(false),
            _ => return None,
        },
        "line-height" => Decl::LineHeight(line_height(value)?),
        "text-align" => Decl::Align(align(&lower)?),
        "vertical-align" => Decl::VAlign(match lower.as_str() {
            "top" | "text-top" => VAlign::Top,
            "middle" => VAlign::Middle,
            "bottom" | "text-bottom" => VAlign::Bottom,
            "sub" => VAlign::Sub,
            "super" => VAlign::Super,
            "baseline" => VAlign::Baseline,
            _ => return None,
        }),
        "white-space" => Decl::Space(match lower.as_str() {
            "normal" => Space::Normal,
            "pre" => Space::Pre,
            "nowrap" => Space::NoWrap,
            "pre-wrap" => Space::PreWrap,
            "pre-line" => Space::PreLine,
            _ => return None,
        }),
        "width" => Decl::Width(size(&lower)?),
        "min-width" => Decl::MinWidth(size(&lower)?),
        "max-width" => Decl::MaxWidth(size(&lower)?),
        "height" => Decl::Height(size(&lower)?),
        "text-decoration" => Decl::Lines(Lines {
            under: lower.contains("underline"),
            through: lower.contains("line-through"),
            over: lower.contains("overline"),
        }),
        "letter-spacing" if lower == "normal" => Decl::LetterSpacing(Length::Px(0.0)),
        "letter-spacing" => Decl::LetterSpacing(length(&lower, quirks)?),
        "text-indent" => Decl::Indent(length(&lower, quirks)?),
        "text-transform" => Decl::Case(match lower.as_str() {
            "uppercase" => Case::Upper,
            "lowercase" => Case::Lower,
            "capitalize" => Case::Capitalize,
            "none" => Case::None,
            _ => return None,
        }),
        "display" => Decl::Display(match lower.as_str() {
            "none" => Display::None,
            "inline" => Display::Inline,
            "inline-block" | "inline-table" => Display::InlineBlock,
            "list-item" => Display::ListItem,
            "table" => Display::Table,
            "block" => Display::Block,
            other if other.starts_with("table-") => Display::TablePart,
            _ => return None,
        }),
        "visibility" => Decl::Visible(lower == "visible"),
        "list-style-type" => Decl::Marker(marker(&lower)?),
        "list-style" => Decl::Marker(words(&lower).into_iter().find_map(marker)?),
        _ => return box_property(name, value, quirks, out),
    });
    Some(())
}

/// The declarations between two braces or of a `style` attribute.
pub(super) fn declarations(text: &str, quirks: bool) -> Vec<(Decl, bool)> {
    let mut out = Vec::new();
    for part in split_outside(text, ';') {
        let Some((name, value)) = part.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let (value, important) = match value.rsplit_once('!') {
            Some((v, word)) if word.trim().eq_ignore_ascii_case("important") => (v.trim(), true),
            _ => (value, false),
        };
        let mut decls = Vec::new();
        let name = name.trim().to_ascii_lowercase();
        if property(&name, value, quirks, &mut decls).is_some() {
            out.extend(decls.into_iter().map(|d| (d, important)));
        }
    }
    out
}

/// Splits at `at`, but not inside brackets or quotes.
fn split_outside(text: &str, at: char) -> Vec<&str> {
    let (mut out, mut from, mut depth, mut quote) = (Vec::new(), 0, 0usize, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth = depth.saturating_sub(1),
            (None, _) if c == at && depth == 0 => {
                out.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}
