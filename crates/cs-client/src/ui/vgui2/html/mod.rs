//! Web pages in the message window (`MOTD.res`) and in the `HTML` panels of the game.
//!
//! The original shows them with Chromium 18. This is a small part of that browser: the tags,
//! attributes and styles that the pages of servers and plugins use, laid out by the same rules in
//! whole pixels. It never loads anything: no pictures, no other sheets, no scripts.

mod bar;
mod boxes;
mod canvas;
mod charset;
mod color;
mod columns;
mod css;
mod dom;
mod entities;
mod fonts;
mod hints;
mod layout;
mod lines;
mod paint;
mod selector;
mod style;
mod table;
mod tags;
mod token;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use boxes::{Boxed, Builder};
use color::Rgba;
use layout::{Item, Measure, Page};
use style::Base;

pub use bar::{HtmlBarColors, HtmlView, show_html_page};
pub use paint::paint_html_doc_vgui;

/// A page, ready to be laid out for any width.
#[derive(Default)]
pub struct HtmlDoc {
    /// Tells pages apart: the same text gives the same number.
    number: u64,
    root: Option<Boxed>,
    quirks: bool,
    background: Rgba,
    /// The colour of the window, under a page without its own.
    behind: Rgba,
    /// The addresses of the links in the order of the page.
    links: Vec<String>,
    /// The page as it was laid out last, with the width.
    done: RefCell<Option<(i32, Rc<Page>)>>,
}

/// A piece of text at its place on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct HtmlText {
    pub text: String,
    /// Left side and baseline.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    /// Size in pixels.
    pub size: u32,
    pub bold: bool,
    pub italic: bool,
    pub color: Rgba,
    /// The colour while the mouse is over it.
    pub hover_color: Rgba,
    pub underline: bool,
    pub hover_underline: bool,
    pub link: Option<String>,
}

fn build(page: &str, base: Base) -> HtmlDoc {
    let dom = dom::parse(page);
    let styles = style::compute(&dom, base);
    let root = Builder {
        dom: &dom,
        styles: &styles,
    }
    .page();
    let back = |id: usize| styles.of[id].as_ref().map(|s| s.background);
    let backs = [back(dom::HTML), back(dom::BODY)].into_iter().flatten();
    let mut number = DefaultHasher::new();
    (page, base == Base::Page).hash(&mut number);
    HtmlDoc {
        number: number.finish(),
        root,
        quirks: dom.quirks,
        background: backs.into_iter().find(|b| b[3] > 0).unwrap_or([0; 4]),
        behind: if base == Base::Page {
            color::WHITE
        } else {
            color::BLACK
        },
        links: styles.links,
        done: RefCell::new(None),
    }
}

/// The text of an `HTML` panel of the game's own windows. Text without any tag keeps its lines.
pub fn parse_html_doc(html: &str) -> HtmlDoc {
    let tag = |(at, _): (usize, &str)| {
        let next = html[at + 1..].chars().next();
        next.is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!')
    };
    if html.match_indices('<').any(tag) {
        return build(html, Base::Panel);
    }
    let text = html.replace("\r\n", "\n");
    build(
        &format!("<div style='white-space:pre-wrap'>{text}</div>"),
        Base::Panel,
    )
}

/// A message of the day, as the browser of the original reads it.
pub fn parse_html_page(message: &str) -> HtmlDoc {
    build(&charset::decode(message), Base::Page)
}

impl HtmlDoc {
    /// The colour behind the page, or none.
    pub fn background(&self) -> Option<[u8; 4]> {
        Some(self.background).filter(|b| b[3] > 0)
    }

    fn page(&self, width: i32, fonts: &mut dyn Measure) -> Rc<Page> {
        let mut done = self.done.borrow_mut();
        if let Some((_, page)) = done.as_ref().filter(|(have, _)| *have == width) {
            return page.clone();
        }
        let under = color::over(self.background, self.behind);
        let page = Rc::new(match &self.root {
            Some(root) => layout::layout(root, width, self.quirks, under, fonts),
            None => Page {
                items: Vec::new(),
                width,
                height: 0,
            },
        });
        *done = Some((width, page.clone()));
        page
    }

    /// All text of the page in a window of this width, from the top to the bottom.
    pub fn texts(&self, width: i32) -> Vec<HtmlText> {
        let mut fonts = fonts::Fonts::default();
        let mut loader = fonts::Loader {
            fonts: &mut fonts,
            vfs: None,
        };
        self.texts_with(width, &mut loader)
    }

    fn texts_with(&self, width: i32, fonts: &mut dyn Measure) -> Vec<HtmlText> {
        let page = self.page(width, fonts);
        let texts = page.items.iter().filter_map(|item| match item {
            Item::Text {
                x,
                y,
                width,
                text,
                style,
                ..
            } => Some(HtmlText {
                text: text.clone(),
                x: *x,
                y: *y,
                width: *width,
                size: style.font.pixels,
                bold: style.font.bold,
                italic: style.font.italic,
                color: style.look[0].color,
                hover_color: style.look[1].color,
                underline: style.look[0].lines.under,
                hover_underline: style.look[1].lines.under,
                link: style.link.and_then(|l| self.links.get(l).cloned()),
            }),
            _ => None,
        });
        texts.collect()
    }
}
