//! The elements of a page. Wrong and cut pages give the same elements as in a browser: this
//! follows the tree construction of HTML 5.

use super::tags::{is_block, is_formatting, is_heading, is_section, is_special, is_void};
use super::token::{Token, Tokens};

/// Elements inside each other; deeper ones become neighbours.
const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 16_384;

#[derive(Debug, Clone, Default)]
pub(super) struct Node {
    /// Empty for text.
    pub tag: String,
    pub text: String,
    pub attrs: Vec<(String, String)>,
    pub parent: usize,
    pub kids: Vec<usize>,
    /// The place among the elements of the parent, from 1, and whether it is the last.
    pub nth: i32,
    pub last: bool,
}

impl Node {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        let found = self.attrs.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

#[derive(Debug)]
pub(super) struct Dom {
    pub nodes: Vec<Node>,
    pub quirks: bool,
    /// The text of all `<style>` elements.
    pub sheet: String,
}

pub(super) const HTML: usize = 0;
pub(super) const BODY: usize = 1;

/// Where the next tag goes, from the innermost element that has a say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Body,
    Cell,
    Caption,
    Row,
    Section,
    Table,
    Columns,
}

const ROW: [&str; 3] = ["tr", "table", "html"];
const SECTION: [&str; 5] = ["tbody", "thead", "tfoot", "table", "html"];

fn implied_end(tag: &str) -> bool {
    matches!(
        tag,
        "dd" | "dt" | "li" | "option" | "optgroup" | "p" | "rp" | "rt"
    )
}

struct Builder {
    dom: Dom,
    open: Vec<usize>,
    /// The formatting elements to open again; `None` marks the edge of a cell.
    formats: Vec<Option<usize>>,
    /// Something of the body was seen.
    started: bool,
    foster: bool,
}

impl Builder {
    fn tag(&self, id: usize) -> &str {
        &self.dom.nodes[id].tag
    }

    fn current(&self) -> usize {
        self.open.last().copied().unwrap_or(BODY)
    }

    fn mode(&self) -> Mode {
        for id in self.open.iter().rev() {
            match self.tag(*id) {
                "td" | "th" => return Mode::Cell,
                "caption" => return Mode::Caption,
                "tr" => return Mode::Row,
                "table" => return Mode::Table,
                "colgroup" => return Mode::Columns,
                tag if is_section(tag) => return Mode::Section,
                _ => {}
            }
        }
        Mode::Body
    }

    /// The parent of the next node, and the child it goes before.
    fn place(&self) -> (usize, Option<usize>) {
        let at = self.current();
        let tag = self.tag(at);
        if !self.foster || !(matches!(tag, "table" | "tr") || is_section(tag)) {
            return (at, None);
        }
        // What does not belong into a table goes before it.
        let table = self.open.iter().rposition(|id| self.tag(*id) == "table");
        match table.map(|at| self.open[at]) {
            Some(table) => (self.dom.nodes[table].parent, Some(table)),
            None => (at, None),
        }
    }

    fn attach(&mut self, id: usize, parent: usize, before: Option<usize>) {
        self.dom.nodes[id].parent = parent;
        let kids = &mut self.dom.nodes[parent].kids;
        let at = before.and_then(|b| kids.iter().position(|k| *k == b));
        kids.insert(at.unwrap_or(kids.len()), id);
    }

    fn detach(&mut self, id: usize) {
        let parent = self.dom.nodes[id].parent;
        self.dom.nodes[parent].kids.retain(|k| *k != id);
    }

    fn text(&mut self, text: &str) {
        let (parent, before) = self.place();
        let kids = &self.dom.nodes[parent].kids;
        let end = match before {
            Some(b) => kids.iter().position(|k| *k == b).unwrap_or(kids.len()),
            None => kids.len(),
        };
        let last = end.checked_sub(1).map(|at| kids[at]);
        if let Some(last) = last.filter(|l| self.tag(*l).is_empty()) {
            self.dom.nodes[last].text.push_str(text);
        } else if self.dom.nodes.len() < MAX_NODES {
            self.dom.nodes.push(Node {
                text: text.to_string(),
                ..Node::default()
            });
            self.attach(self.dom.nodes.len() - 1, parent, before);
        }
    }

    fn insert(&mut self, tag: &str, attrs: Vec<(String, String)>) -> Option<usize> {
        if self.dom.nodes.len() >= MAX_NODES {
            return None;
        }
        if self.open.len() >= MAX_DEPTH {
            self.open.pop();
        }
        let (parent, before) = self.place();
        let id = self.dom.nodes.len();
        self.dom.nodes.push(Node {
            tag: tag.to_string(),
            attrs,
            ..Node::default()
        });
        self.attach(id, parent, before);
        if !is_void(tag) {
            self.open.push(id);
        }
        Some(id)
    }

    /// Whether one of `tags` is open inside the innermost cell, table or `extra` element.
    fn in_scope(&self, tags: &[&str], extra: &[&str]) -> bool {
        for id in self.open.iter().rev() {
            let tag = self.tag(*id);
            if tags.contains(&tag) {
                return true;
            }
            let edge = matches!(
                tag,
                "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object"
            );
            if edge || extra.contains(&tag) {
                return false;
            }
        }
        false
    }

    fn in_table_scope(&self, tag: &str) -> bool {
        let inner = self.open.iter().rev();
        inner
            .map(|id| self.tag(*id))
            .take_while(|t| *t != "table" || tag == "table")
            .any(|t| t == tag)
    }

    /// Closes up to and with the innermost of `tags`. The page itself stays open.
    fn pop_through(&mut self, tags: &[&str]) {
        while self.open.len() > 2 {
            let id = self.open.pop().unwrap_or(BODY);
            if tags.contains(&self.tag(id)) {
                break;
            }
        }
    }

    /// Closes what is inside the innermost of `tags`.
    fn pop_to(&mut self, tags: &[&str]) {
        while self.open.len() > 2 && !tags.contains(&self.tag(self.current())) {
            self.open.pop();
        }
    }

    fn close_implied(&mut self, but: &str) {
        while self.open.len() > 2 {
            let tag = self.tag(self.current());
            if !implied_end(tag) || tag == but {
                break;
            }
            self.open.pop();
        }
    }

    fn close_p(&mut self) {
        if self.in_scope(&["p"], &["button"]) {
            self.close_implied("p");
            self.pop_through(&["p"]);
        }
    }

    fn clear_formats(&mut self) {
        while self.formats.pop().flatten().is_some() {}
    }

    fn close_cell(&mut self) {
        self.pop_through(&["td", "th"]);
        self.clear_formats();
    }

    /// Opens the formatting elements again that a block has closed.
    fn reopen(&mut self) {
        let mut from = self.formats.len();
        while from > 0 {
            match self.formats[from - 1] {
                Some(id) if !self.open.contains(&id) => from -= 1,
                _ => break,
            }
        }
        for at in from..self.formats.len() {
            let Some(id) = self.formats[at] else { continue };
            let (tag, attrs) = (self.tag(id).to_string(), self.dom.nodes[id].attrs.clone());
            match self.insert(&tag, attrs) {
                Some(id) => self.formats[at] = Some(id),
                None => return,
            }
        }
    }

    /// The end tag of a formatting element (the "adoption agency" of HTML 5).
    fn end_formatting(&mut self, tag: &str) {
        for _ in 0..8 {
            let edge = self.formats.iter().rposition(Option::is_none);
            let listed = self
                .formats
                .iter()
                .rposition(|f| f.is_some_and(|id| self.tag(id) == tag));
            let Some(listed) = listed.filter(|at| edge.is_none_or(|e| e < *at)) else {
                self.end_other(tag);
                return;
            };
            let format = self.formats[listed].unwrap_or(BODY);
            let Some(at) = self.open.iter().position(|id| *id == format) else {
                self.formats.remove(listed);
                return;
            };
            if !self.in_scope(&[tag], &[]) {
                return;
            }
            let block = (at + 1..self.open.len()).find(|i| is_special(self.tag(self.open[*i])));
            let Some(block_at) = block else {
                self.open.truncate(at);
                self.formats.remove(listed);
                return;
            };
            let block = self.open[block_at];
            let above = self.open[at - 1];
            let mut mark = listed;
            let mut last = block;
            let mut i = block_at;
            let mut turns = 0;
            while i > at + 1 {
                i -= 1;
                let node = self.open[i];
                let entry = self.formats.iter().position(|f| *f == Some(node));
                let Some(entry) = entry.filter(|_| turns < 3) else {
                    self.open.remove(i);
                    if let Some(entry) = entry {
                        self.formats.remove(entry);
                        mark -= usize::from(entry < mark);
                    }
                    continue;
                };
                turns += 1;
                let Some(copy) = self.copy(node) else { return };
                self.formats[entry] = Some(copy);
                self.open[i] = copy;
                if last == block {
                    mark = entry + 1;
                }
                self.detach(last);
                self.attach(last, copy, None);
                last = copy;
            }
            self.detach(last);
            let in_table = matches!(self.tag(above), "table" | "tr") || is_section(self.tag(above));
            let table = self
                .open
                .iter()
                .rfind(|id| self.tag(**id) == "table")
                .copied();
            match table.filter(|_| in_table) {
                Some(table) => self.attach(last, self.dom.nodes[table].parent, Some(table)),
                None => self.attach(last, above, None),
            }
            let Some(copy) = self.copy(format) else {
                return;
            };
            let kids = std::mem::take(&mut self.dom.nodes[block].kids);
            for kid in &kids {
                self.dom.nodes[*kid].parent = copy;
            }
            self.dom.nodes[copy].kids = kids;
            self.attach(copy, block, None);
            let old = self.formats.iter().position(|f| *f == Some(format));
            if let Some(old) = old {
                self.formats.remove(old);
                mark -= usize::from(old < mark);
            }
            self.formats
                .insert(mark.min(self.formats.len()), Some(copy));
            self.open.retain(|id| *id != format);
            let at = self.open.iter().position(|id| *id == block);
            self.open
                .insert(at.map_or(self.open.len(), |a| a + 1), copy);
        }
    }

    /// The same element without its place and its children.
    fn copy(&mut self, id: usize) -> Option<usize> {
        if self.dom.nodes.len() >= MAX_NODES {
            return None;
        }
        let node = &self.dom.nodes[id];
        let copy = Node {
            tag: node.tag.clone(),
            attrs: node.attrs.clone(),
            parent: node.parent,
            ..Node::default()
        };
        self.dom.nodes.push(copy);
        Some(self.dom.nodes.len() - 1)
    }

    /// The end tag of an element without rules of its own.
    fn end_other(&mut self, tag: &str) {
        for at in (2..self.open.len()).rev() {
            let found = self.tag(self.open[at]);
            if found == tag {
                self.open.truncate(at);
                return;
            }
            if is_special(found) {
                return;
            }
        }
    }

    /// The start tags with a place of their own in a table; the others give their `attrs` back.
    fn start_in_table(
        &mut self,
        tag: &str,
        attrs: Vec<(String, String)>,
    ) -> Result<(), Vec<(String, String)>> {
        // Every round closes or opens something on the way to the right place.
        for _ in 0..2 * MAX_DEPTH {
            let part = matches!(tag, "td" | "th" | "tr" | "caption" | "col" | "colgroup")
                || is_section(tag);
            match self.mode() {
                Mode::Body => return if part { Ok(()) } else { Err(attrs) },
                Mode::Cell if part => self.close_cell(),
                Mode::Caption if part => {
                    self.pop_through(&["caption"]);
                    self.clear_formats();
                }
                Mode::Cell | Mode::Caption => return Err(attrs),
                Mode::Columns if tag == "col" => {
                    self.insert(tag, attrs);
                    return Ok(());
                }
                Mode::Columns => self.pop_through(&["colgroup"]),
                Mode::Row => match tag {
                    "td" | "th" => {
                        self.pop_to(&ROW);
                        if self.insert(tag, attrs).is_some() {
                            self.formats.push(None);
                        }
                        return Ok(());
                    }
                    _ if part => self.pop_through(&["tr"]),
                    "table" => self.pop_through(&["table"]),
                    _ => return Err(attrs),
                },
                Mode::Section => match tag {
                    "tr" => {
                        self.pop_to(&SECTION);
                        self.insert(tag, attrs);
                        return Ok(());
                    }
                    "td" | "th" => {
                        self.pop_to(&SECTION);
                        self.insert("tr", Vec::new());
                    }
                    _ if part => self.pop_through(&["tbody", "thead", "tfoot"]),
                    "table" => self.pop_through(&["table"]),
                    _ => return Err(attrs),
                },
                Mode::Table => match tag {
                    "td" | "th" | "tr" => {
                        self.pop_to(&["table"]);
                        self.insert("tbody", Vec::new());
                    }
                    "col" => {
                        self.pop_to(&["table"]);
                        self.insert("colgroup", Vec::new());
                    }
                    "caption" => {
                        self.pop_to(&["table"]);
                        self.insert(tag, attrs);
                        self.formats.push(None);
                        return Ok(());
                    }
                    _ if part => {
                        self.pop_to(&["table"]);
                        self.insert(tag, attrs);
                        return Ok(());
                    }
                    "table" => self.pop_through(&["table"]),
                    _ => return Err(attrs),
                },
            }
            if self.dom.nodes.len() >= MAX_NODES {
                break;
            }
        }
        Ok(())
    }

    fn start(&mut self, tag: &str, attrs: Vec<(String, String)>) {
        match tag {
            "html" | "body" => {
                let node = &mut self.dom.nodes[if tag == "html" { HTML } else { BODY }];
                for (key, value) in attrs {
                    if node.attr(&key).is_none() {
                        node.attrs.push((key, value));
                    }
                }
                self.started |= tag == "body";
                return;
            }
            "head" | "meta" | "link" | "base" | "title" | "script" | "style" | "noscript"
            | "iframe" | "noembed" | "noframes" | "frameset" | "frame" => return,
            _ => self.started = true,
        }
        let Err(attrs) = self.start_in_table(tag, attrs) else {
            return;
        };
        self.foster = !matches!(self.mode(), Mode::Body | Mode::Cell | Mode::Caption);
        self.start_in_body(tag, attrs);
        self.foster = false;
    }

    fn start_in_body(&mut self, tag: &str, attrs: Vec<(String, String)>) {
        if is_block(tag) || is_heading(tag) {
            self.close_p();
            if is_heading(tag) && is_heading(self.tag(self.current())) {
                self.open.pop();
            }
            self.insert(tag, attrs);
            return;
        }
        match tag {
            "li" | "dd" | "dt" => {
                let same: &[&str] = if tag == "li" { &["li"] } else { &["dd", "dt"] };
                for at in (2..self.open.len()).rev() {
                    let found = self.tag(self.open[at]);
                    if same.contains(&found) {
                        self.pop_through(same);
                        break;
                    }
                    if is_special(found) && !matches!(found, "address" | "div" | "p") {
                        break;
                    }
                }
                self.close_p();
                self.insert(tag, attrs);
            }
            "table" => {
                // Without a document type a table stays inside the paragraph.
                if !self.dom.quirks {
                    self.close_p();
                }
                self.insert(tag, attrs);
            }
            "a" | "nobr" => {
                let from = self.formats.iter().rposition(Option::is_none);
                let from = from.map_or(0, |at| at + 1);
                let mut open = self.formats[from..].iter().flatten().copied();
                let same = open.rfind(|id| self.tag(*id) == tag);
                if let Some(id) = same {
                    self.end_formatting(tag);
                    self.formats.retain(|f| *f != Some(id));
                    self.open.retain(|o| *o != id);
                }
                self.format(tag, attrs);
            }
            _ if is_formatting(tag) => self.format(tag, attrs),
            "applet" | "marquee" | "object" => {
                self.reopen();
                self.insert(tag, attrs);
                self.formats.push(None);
            }
            _ => {
                self.reopen();
                self.insert(tag, attrs);
            }
        }
    }

    fn format(&mut self, tag: &str, attrs: Vec<(String, String)>) {
        self.reopen();
        let id = self.insert(tag, attrs);
        self.formats.extend(id.map(Some));
    }

    fn end(&mut self, tag: &str) {
        match tag {
            "br" => return self.start("br", Vec::new()),
            "table" if self.in_table_scope("table") => {
                self.pop_through(&["table"]);
                // The marks of the cells that were still open.
                let marked = ["td", "th", "caption", "applet", "marquee", "object"];
                let cells = |id: &&usize| marked.contains(&self.tag(**id));
                let open = self.open.iter().filter(cells).count();
                while self.formats.iter().filter(|f| f.is_none()).count() > open {
                    self.clear_formats();
                }
                return;
            }
            "td" | "th" if self.in_table_scope(tag) => {
                self.close_implied("");
                self.pop_through(&[tag]);
                return self.clear_formats();
            }
            "tr" | "tbody" | "thead" | "tfoot" | "caption" if self.in_table_scope(tag) => {
                if self.mode() == Mode::Cell {
                    self.close_cell();
                }
                if tag == "caption" {
                    self.clear_formats();
                }
                return self.pop_through(&[tag]);
            }
            "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" | "caption" | "table" | "body"
            | "html" | "head" => return,
            _ => {}
        }
        self.foster = !matches!(self.mode(), Mode::Body | Mode::Cell | Mode::Caption);
        match tag {
            "p" => {
                if !self.in_scope(&["p"], &["button"]) {
                    self.started = true;
                    self.insert("p", Vec::new());
                }
                self.close_p();
            }
            "li" => {
                if self.in_scope(&["li"], &["ol", "ul"]) {
                    self.close_implied("li");
                    self.pop_through(&["li"]);
                }
            }
            _ if is_formatting(tag) => self.end_formatting(tag),
            _ if is_heading(tag) => {
                let any = ["h1", "h2", "h3", "h4", "h5", "h6"];
                if self.in_scope(&any, &[]) {
                    self.close_implied("");
                    self.pop_through(&any);
                }
            }
            _ if is_block(tag) || matches!(tag, "dd" | "dt" | "button") => {
                if self.in_scope(&[tag], &[]) {
                    self.close_implied(tag);
                    self.pop_through(&[tag]);
                }
            }
            "applet" | "marquee" | "object" => {
                if self.in_scope(&[tag], &[]) {
                    self.pop_through(&[tag]);
                    self.clear_formats();
                }
            }
            _ => self.end_other(tag),
        }
        self.foster = false;
    }

    fn characters(&mut self, text: &str) {
        let blank = text.chars().all(|c| c.is_ascii_whitespace());
        if blank && !self.started {
            return;
        }
        self.started = true;
        if matches!(self.mode(), Mode::Body | Mode::Cell | Mode::Caption) {
            self.reopen();
            self.text(text);
            return;
        }
        let tag = self.tag(self.current());
        let in_table = matches!(tag, "table" | "tr" | "colgroup") || is_section(tag);
        if blank && in_table {
            return;
        }
        if tag == "colgroup" {
            self.open.pop();
        }
        self.foster = true;
        self.reopen();
        self.text(text);
        self.foster = false;
    }
}

/// The elements of `page`.
pub(super) fn parse(page: &str) -> Dom {
    let element = |tag: &str| Node {
        tag: tag.to_string(),
        nth: 1,
        last: true,
        ..Node::default()
    };
    let mut nodes = vec![element("html"), element("body")];
    nodes[HTML].kids.push(BODY);
    let mut b = Builder {
        dom: Dom {
            nodes,
            quirks: true,
            sheet: String::new(),
        },
        open: vec![HTML, BODY],
        formats: Vec::new(),
        started: false,
        foster: false,
    };
    let mut first = true;
    let mut raw = String::new();
    let mut skip_newline = false;
    for token in Tokens::new(page) {
        let skip = std::mem::take(&mut skip_newline);
        let blank = matches!(&token, Token::Text(t) if t.trim().is_empty());
        match token {
            Token::Doctype(quirks) => {
                if first {
                    b.dom.quirks = quirks;
                }
            }
            Token::Start(tag, attrs) => {
                skip_newline = matches!(tag.as_str(), "pre" | "listing" | "textarea");
                let hidden = matches!(
                    tag.as_str(),
                    "script"
                        | "style"
                        | "title"
                        | "textarea"
                        | "iframe"
                        | "noembed"
                        | "noframes"
                        | "noscript"
                );
                b.start(&tag, attrs);
                if hidden {
                    raw = tag;
                }
            }
            Token::End(tag) => {
                raw.clear();
                b.end(&tag);
            }
            Token::Text(text) => match raw.as_str() {
                "style" => {
                    b.dom.sheet.push_str(&text);
                    b.dom.sheet.push('\n');
                }
                "" => {
                    let text = text.replace("\r\n", "\n").replace('\r', "\n");
                    let text = text.replace('\0', "");
                    let text = match text.strip_prefix('\n') {
                        Some(after) if skip => after,
                        _ => &text,
                    };
                    if !text.is_empty() {
                        b.characters(text);
                    }
                }
                _ => {}
            },
        }
        first &= blank;
    }
    let mut dom = b.dom;
    for id in 0..dom.nodes.len() {
        let kids = dom.nodes[id].kids.clone();
        let mut nth = 0;
        let mut last = None;
        for kid in kids {
            if !dom.nodes[kid].tag.is_empty() {
                nth += 1;
                dom.nodes[kid].nth = nth;
                last = Some(kid);
            }
        }
        if let Some(last) = last {
            dom.nodes[last].last = true;
        }
    }
    dom
}
