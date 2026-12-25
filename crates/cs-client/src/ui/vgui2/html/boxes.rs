//! Turns the elements into boxes: blocks, lines of text and tables.

use std::cell::Cell;
use std::rc::Rc;

use super::css::{Case, Display, Marker};
use super::dom::{Dom, HTML};
use super::hints::attr_int;
use super::style::{Style, Styles};
use super::table::Table;

/// Part of the content of a line.
pub(super) enum Piece {
    Text(Rc<Style>, String),
    Break(Rc<Style>),
    /// The start and the end of an inline element.
    Open(Rc<Style>),
    Close(Rc<Style>),
    /// A box that stands in the line like a letter.
    Atom(Boxed),
}

pub(super) enum Kind {
    Blocks(Vec<Boxed>),
    Lines(Vec<Piece>),
    Table(Box<Table>),
}

/// The sign in front of a list item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sign {
    Disc,
    Circle,
    Square,
    Text(String),
}

pub(super) struct Boxed {
    pub style: Rc<Style>,
    pub kind: Kind,
    pub sign: Option<Sign>,
    /// The page or its body: the edges of the page.
    pub is_root: bool,
    pub is_body: bool,
    /// The smallest and the widest useful width, once they are known.
    pub widths: Cell<Option<(i32, i32)>>,
}

impl Boxed {
    pub(super) fn new(style: Rc<Style>, kind: Kind) -> Self {
        Self {
            style,
            kind,
            sign: None,
            is_root: false,
            is_body: false,
            widths: Cell::new(None),
        }
    }
}

pub(super) struct Builder<'a> {
    pub dom: &'a Dom,
    pub styles: &'a Styles,
}

/// The content of a block while it is put together.
struct Content {
    style: Rc<Style>,
    blocks: Vec<Boxed>,
    line: Vec<Piece>,
    /// The inline elements around the current place.
    open: Vec<Rc<Style>>,
}

impl Content {
    fn is_empty_line(&self) -> bool {
        self.line.iter().all(|piece| match piece {
            Piece::Text(style, text) => {
                let blank = |c: char| c.is_ascii_whitespace();
                text.is_empty() || (!style.keeps_spaces() && text.chars().all(blank))
            }
            Piece::Open(style) | Piece::Close(style) => {
                style.border.iter().all(|b| b.width == 0)
                    && style.padding.iter().all(|p| p.of(1000) == 0)
            }
            Piece::Break(_) | Piece::Atom(_) => false,
        })
    }

    /// Ends the line before a block; the inline elements go on after it.
    fn block(&mut self, block: Boxed) {
        for style in self.open.iter().rev() {
            self.line.push(Piece::Close(style.clone()));
        }
        self.end_line();
        self.blocks.push(block);
        for style in &self.open {
            self.line.push(Piece::Open(style.clone()));
        }
    }

    fn end_line(&mut self) {
        let empty = self.is_empty_line();
        let line = std::mem::take(&mut self.line);
        if !empty {
            let style = Rc::new(self.style.inner());
            self.blocks.push(Boxed::new(style, Kind::Lines(line)));
        }
    }

    fn finish(mut self) -> Kind {
        if self.blocks.is_empty() {
            let line = if self.is_empty_line() {
                Vec::new()
            } else {
                self.line
            };
            return Kind::Lines(line);
        }
        self.end_line();
        Kind::Blocks(self.blocks)
    }
}

fn change_case(text: &str, case: Case) -> String {
    match case {
        Case::None => text.to_string(),
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Capitalize => {
            let mut inside = false;
            let mut out = String::with_capacity(text.len());
            for c in text.chars() {
                if inside {
                    out.push(c);
                } else {
                    out.extend(c.to_uppercase());
                }
                inside = c.is_alphanumeric() || c == '\'';
            }
            out
        }
    }
}

fn letters(mut number: i32, first: u8) -> String {
    let mut out = Vec::new();
    while number > 0 {
        number -= 1;
        out.push(char::from(first + (number % 26) as u8));
        number /= 26;
    }
    out.iter().rev().collect()
}

fn roman(mut number: i32) -> String {
    const SIGNS: [(i32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while number >= value {
            out.push_str(sign);
            number -= value;
        }
    }
    out
}

fn sign(marker: Marker, number: i32) -> Option<Sign> {
    let text = match marker {
        Marker::None => return None,
        Marker::Disc => return Some(Sign::Disc),
        Marker::Circle => return Some(Sign::Circle),
        Marker::Square => return Some(Sign::Square),
        Marker::LowerAlpha if number > 0 => letters(number, b'a'),
        Marker::UpperAlpha if number > 0 => letters(number, b'A'),
        Marker::LowerRoman if (1..4000).contains(&number) => roman(number),
        Marker::UpperRoman if (1..4000).contains(&number) => roman(number).to_uppercase(),
        _ => number.to_string(),
    };
    Some(Sign::Text(text))
}

impl Builder<'_> {
    pub(super) fn style(&self, id: usize) -> Option<Rc<Style>> {
        let style = self.styles.of[id].clone();
        style.filter(|s| s.display != Display::None)
    }

    pub(super) fn page(&self) -> Option<Boxed> {
        let mut root = self.block(HTML, self.style(HTML)?);
        root.is_root = true;
        if let Kind::Blocks(kids) = &mut root.kind {
            for kid in kids {
                kid.is_body = true;
            }
        }
        Some(root)
    }

    /// The box of a block element with all that is inside.
    pub(super) fn block(&self, id: usize, style: Rc<Style>) -> Boxed {
        let mut content = Content {
            style: style.clone(),
            blocks: Vec::new(),
            line: Vec::new(),
            open: Vec::new(),
        };
        self.kids(id, &style, &mut content);
        Boxed::new(style, content.finish())
    }

    /// A block; `number` is the one of a list item.
    fn item(&self, id: usize, style: Rc<Style>, number: i32) -> Boxed {
        let mut out = self.block(id, style);
        if out.style.display == Display::ListItem {
            out.sign = sign(out.style.marker, number);
        }
        out
    }

    fn kids(&self, id: usize, style: &Rc<Style>, content: &mut Content) {
        let start = self.dom.nodes[id].attr("start").and_then(attr_int);
        let mut number: i32 = start.unwrap_or(1);
        for &kid in &self.dom.nodes[id].kids {
            let node = &self.dom.nodes[kid];
            if node.tag.is_empty() {
                let text = change_case(&node.text, style.case);
                content.line.push(Piece::Text(style.clone(), text));
                continue;
            }
            if node.tag == "li" {
                number = node.attr("value").and_then(attr_int).unwrap_or(number);
            }
            let Some(own) = self.style(kid) else { continue };
            match (node.tag.as_str(), own.display) {
                ("br", _) => content.line.push(Piece::Break(style.clone())),
                ("img" | "image" | "embed", _) => {
                    // A picture is never loaded; only its place is kept.
                    let kind = Kind::Lines(Vec::new());
                    content.line.push(Piece::Atom(Boxed::new(own, kind)));
                }
                ("table", _) | (_, Display::Table) => {
                    let table = Kind::Table(Box::new(Table::new(self, kid, &own)));
                    let inline = own.display == Display::InlineBlock;
                    let table = Boxed::new(own, table);
                    if inline {
                        content.line.push(Piece::Atom(table));
                    } else {
                        content.block(table);
                    }
                }
                (_, Display::InlineBlock) => {
                    content.line.push(Piece::Atom(self.block(kid, own)));
                }
                (_, Display::Inline) => {
                    content.line.push(Piece::Open(own.clone()));
                    content.open.push(own.clone());
                    self.kids(kid, &own, content);
                    content.open.pop();
                    content.line.push(Piece::Close(own));
                }
                _ => content.block(self.item(kid, own, number)),
            }
            if node.tag == "li" {
                number = number.saturating_add(1);
            }
        }
    }
}
