//! Markdown as the guides in `docs/` use it: heads, paragraphs, lists, tables, quotes, code, links,
//! bold, slanted and `code`.

use std::fmt::Write as _;

use super::page::{code_block, escape};
use super::reference::link;

/// A head of a page: its level, its place and its text without marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub level: usize,
    pub id: String,
    pub text: String,
}

/// Turns the links and the `code` of a text into HTML.
pub trait Links {
    /// The address for the target of a link; `None` leaves only its words.
    fn target(&self, to: &str) -> Option<String>;
    /// The address of something that is named in `code`.
    fn code(&self, code: &str) -> Option<String>;
}

pub fn render(source: &str, links: &dyn Links) -> (String, Vec<Head>) {
    let lines: Vec<&str> = source.lines().collect();
    let mut page = Render {
        links,
        out: String::new(),
        heads: Vec::new(),
    };
    page.blocks(&lines);
    (page.out, page.heads)
}

/// The place of a head as GitHub names it.
pub fn slug(text: &str) -> String {
    let kept = text.chars().filter_map(|c| match c {
        ' ' => Some('-'),
        '-' | '_' => Some(c),
        c if c.is_alphanumeric() => Some(c),
        _ => None,
    });
    kept.flat_map(char::to_lowercase).collect()
}

struct Render<'a> {
    links: &'a dyn Links,
    out: String,
    heads: Vec<Head>,
}

impl Render<'_> {
    fn blocks(&mut self, lines: &[&str]) {
        let mut at = 0;
        while at < lines.len() {
            let line = lines[at];
            let words = line.trim_start();
            if words.is_empty() || words == "---" {
                at += 1;
            } else if let Some(lang) = words.strip_prefix("```") {
                let end = (at + 1..lines.len()).find(|i| lines[*i].trim() == "```");
                let end = end.unwrap_or(lines.len());
                let code = super::docstring::to_the_left(&lines[at + 1..end].join("\n"));
                self.out.push_str(&code_block(lang.trim(), &code));
                at = end + 1;
            } else if let Some((level, text)) = head(line) {
                self.head(level, text);
                at += 1;
            } else if words.starts_with('|') {
                let end = until(lines, at, |l| !l.trim_start().starts_with('|'));
                self.table(&lines[at..end]);
                at = end;
            } else if words.starts_with('>') {
                let end = until(lines, at, |l| !l.trim_start().starts_with('>'));
                let inside: Vec<&str> = lines[at..end]
                    .iter()
                    .map(|l| l.trim_start().trim_start_matches('>').trim_start())
                    .collect();
                self.out.push_str("<blockquote>\n");
                self.blocks(&inside);
                self.out.push_str("</blockquote>\n");
                at = end;
            } else if item(line).is_some() {
                at = self.list(lines, at);
            } else {
                let end = until(lines, at + 1, starts_block);
                let text: Vec<&str> = lines[at..end].iter().map(|l| l.trim()).collect();
                let _ = writeln!(self.out, "<p>{}</p>", self.line(&text.join(" ")));
                at = end;
            }
        }
    }

    fn head(&mut self, level: usize, text: &str) {
        let mut id = slug(&super::reference::plain(text));
        let first = id.clone();
        let mut more = 0;
        while self.heads.iter().any(|h| h.id == id) {
            more += 1;
            id = format!("{first}-{more}");
        }
        let _ = writeln!(
            self.out,
            "<h{level} id=\"{id}\">{}</h{level}>",
            self.line(text)
        );
        let text = super::reference::plain(text);
        self.heads.push(Head { level, id, text });
    }

    fn table(&mut self, lines: &[&str]) {
        let rule = |line: &str| line.chars().all(|c| "|-: ".contains(c));
        let has_head = lines.len() > 1 && rule(lines[1]);
        self.out.push_str("<table>");
        for (number, line) in lines.iter().enumerate() {
            if rule(line) && number == 1 {
                continue;
            }
            let cells = cells(line);
            let head = has_head && number == 0;
            if head && cells.iter().all(|c| c.is_empty()) {
                continue;
            }
            let tag = if head { "th" } else { "td" };
            self.out.push_str(if head { "<thead><tr>" } else { "<tr>" });
            for cell in cells {
                let _ = write!(self.out, "<{tag}>{}</{tag}>", self.line(&cell));
            }
            self.out
                .push_str(if head { "</tr></thead>\n" } else { "</tr>\n" });
        }
        self.out.push_str("</table>\n");
    }

    /// The list that begins at `at`; gives the line after it.
    fn list(&mut self, lines: &[&str], mut at: usize) -> usize {
        let deep = |line: &str| line.len() - line.trim_start().len();
        let (left, ordered) = (deep(lines[at]), item(lines[at]).is_some_and(|i| i.0));
        let tag = if ordered { "ol" } else { "ul" };
        let _ = writeln!(self.out, "<{tag}>");
        while at < lines.len() {
            let same = |i: &(bool, &str)| i.0 == ordered && deep(lines[at]) == left;
            let Some((_, first)) = item(lines[at]).filter(same) else {
                break;
            };
            // Everything that stands further right belongs to the item, also after an empty line.
            let end = until(lines, at + 1, |l| !l.trim().is_empty() && deep(l) <= left);
            let mut inside = vec![first];
            let below = &lines[at + 1..end];
            let own = below
                .iter()
                .filter(|l| !l.trim().is_empty())
                .map(|l| deep(l))
                .min();
            inside.extend(
                below
                    .iter()
                    .map(|l| l.get(own.unwrap_or(0)..).unwrap_or("")),
            );
            while inside.last().is_some_and(|l| l.trim().is_empty()) {
                inside.pop();
            }
            self.out.push_str("<li>");
            let before = self.out.len();
            self.blocks(&inside);
            // An item with only words needs no paragraph.
            let html = self.out[before..].trim_end().to_string();
            let only = html.strip_prefix("<p>").and_then(|h| h.split_once("</p>"));
            if let Some((words, rest)) = only.filter(|o| !o.1.contains("<p>")) {
                let html = format!("{words}{rest}");
                self.out.truncate(before);
                self.out.push_str(&html);
            }
            self.out.push_str("</li>\n");
            at = end;
        }
        let _ = writeln!(self.out, "</{tag}>");
        at
    }

    fn line(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['`', '[', '*', '\\']) {
            out.push_str(&escape(&rest[..at]));
            rest = &rest[at..];
            let after = if let Some((code, after)) = span(rest, "`") {
                let shown = format!("<code>{}</code>", escape(code));
                match self.links.code(code) {
                    Some(to) => _ = write!(out, "<a href=\"{}\">{shown}</a>", escape(&to)),
                    None => out.push_str(&shown),
                }
                after
            } else if let Some((words, after)) = span(rest, "**") {
                let _ = write!(out, "<b>{}</b>", self.line(words));
                after
            } else if let Some((words, after)) = span(rest, "*") {
                let _ = write!(out, "<em>{}</em>", self.line(words));
                after
            } else if let Some((words, to, after)) = link(rest) {
                let words = match words.strip_prefix('`').and_then(|w| w.strip_suffix('`')) {
                    Some(code) => format!("<code>{}</code>", escape(code)),
                    None => self.line(words),
                };
                match self.links.target(to) {
                    Some(to) => _ = write!(out, "<a href=\"{}\">{words}</a>", escape(&to)),
                    None => out.push_str(&words),
                }
                after
            } else if rest.starts_with("\\|") || rest.starts_with("\\*") {
                out.push_str(&rest[1..2]);
                &rest[2..]
            } else {
                out.push_str(&escape(&rest[..1]));
                &rest[1..]
            };
            rest = after;
        }
        out.push_str(&escape(rest));
        out
    }
}

/// What stands between two `mark`s at the start of `text`, and what comes after them.
fn span<'a>(text: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    let (inside, after) = text.strip_prefix(mark)?.split_once(mark)?;
    let full = !inside.is_empty() && (mark == "`" || !inside.starts_with(' '));
    full.then_some((inside, after))
}

fn until(lines: &[&str], from: usize, ends: impl Fn(&str) -> bool) -> usize {
    (from..lines.len())
        .find(|i| ends(lines[*i]))
        .unwrap_or(lines.len())
}

fn starts_block(line: &str) -> bool {
    let words = line.trim_start();
    words.is_empty()
        || words.starts_with("```")
        || words.starts_with('|')
        || words.starts_with('>')
        || head(line).is_some()
        || item(line).is_some()
}

pub fn head(line: &str) -> Option<(usize, &str)> {
    let text = line.trim_start_matches('#');
    let level = line.len() - text.len();
    let text = text.strip_prefix(' ')?;
    (1..=6).contains(&level).then_some((level, text.trim()))
}

/// The text of a list item, and whether the list counts.
fn item(line: &str) -> Option<(bool, &str)> {
    let words = line.trim_start();
    if let Some(text) = words
        .strip_prefix("- ")
        .or_else(|| words.strip_prefix("* "))
    {
        return Some((false, text));
    }
    let (number, text) = words.split_once(". ")?;
    let counts = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    counts.then_some((true, text))
}

/// The cells of a row: a `|` in code or behind `\` parts nothing.
pub fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut code = false;
    let mut before = ' ';
    for c in line.chars() {
        match c {
            '|' if !code && before != '\\' => cells.push(String::new()),
            '|' if before == '\\' => {
                let cell = cells.last_mut().expect("one");
                cell.pop();
                cell.push('|');
            }
            c => {
                code ^= c == '`';
                cells.last_mut().expect("one").push(c);
            }
        }
        before = c;
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;

    impl Links for Plain {
        fn target(&self, to: &str) -> Option<String> {
            (to != "gone").then(|| to.to_string())
        }
        fn code(&self, code: &str) -> Option<String> {
            (code == "mod.time").then(|| "api#time".to_string())
        }
    }

    fn html(text: &str) -> String {
        render(text, &Plain).0
    }

    #[test]
    fn paragraphs_heads_and_marks() {
        let (html, heads) = render(
            "# A `b` & c!\n\none\ntwo **bold** *it* < 5\n\n## A b  c",
            &Plain,
        );
        assert_eq!(
            html,
            "<h1 id=\"a-b--c\">A <code>b</code> &amp; c!</h1>\n\
             <p>one two <b>bold</b> <em>it</em> &lt; 5</p>\n\
             <h2 id=\"a-b--c-1\">A b  c</h2>\n"
        );
        assert_eq!(heads[0].text, "A b & c!");
    }

    #[test]
    fn code_is_not_read_as_text() {
        assert_eq!(
            html("`#[x](y)` and `mod.time`"),
            "<p><code>#[x](y)</code> and <a href=\"api#time\"><code>mod.time</code></a></p>\n"
        );
        assert_eq!(
            html("```text\n# no <head>\n| a |\n```"),
            "<pre class=\"code\" data-lang=\"text\"># no &lt;head&gt;\n| a |</pre>\n"
        );
    }

    #[test]
    fn links_lead_on_or_stay_words() {
        assert_eq!(
            html("[a `b`](c.md#d), [e](gone) [f"),
            "<p><a href=\"c.md#d\">a <code>b</code></a>, e [f</p>\n"
        );
    }

    #[test]
    fn lists_hold_lists_and_code() {
        assert_eq!(
            html("- one\n  more\n  - in\n- two\n\n  ```\n  x\n  ```\n\n1. a\n2. b\n"),
            "<ul>\n<li>one more\n<ul>\n<li>in</li>\n</ul></li>\n\
             <li>two\n<pre class=\"code\" data-lang=\"text\">x</pre></li>\n</ul>\n\
             <ol>\n<li>a</li>\n<li>b</li>\n</ol>\n"
        );
    }

    #[test]
    fn tables_keep_a_bar_in_code() {
        assert_eq!(
            html("| a | b |\n|---|---|\n| `x|y` | c \\| d |"),
            "<table><thead><tr><th>a</th><th>b</th></tr></thead>\n\
             <tr><td><code>x|y</code></td><td>c | d</td></tr>\n</table>\n"
        );
    }
}
