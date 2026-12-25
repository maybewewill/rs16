//! Cuts the text of a page into tags and characters, like the tokeniser of HTML 5.

use super::entities;

/// Longer pages than this are cut: a server's message has 1535 bytes.
pub(super) const MAX_PAGE: usize = 64 * 1024;
const MAX_ATTRS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Token {
    Text(String),
    Start(String, Vec<(String, String)>),
    End(String),
    /// Whether the document type asks for the old rules.
    Doctype(bool),
}

pub(super) struct Tokens<'a> {
    rest: &'a str,
    /// The tag whose text is not to be read as tags.
    raw: Option<String>,
}

/// Elements whose text is taken as it is, up to their end tag.
fn is_raw(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" | "plaintext"
    )
}

/// Elements that keep the references but not the tags.
fn is_text_only(tag: &str) -> bool {
    matches!(tag, "title" | "textarea")
}

/// The place of `</tag` in `text`.
fn end_of_raw(text: &str, tag: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find("</") {
        let at = from + at;
        let name = text.as_bytes().get(at + 2..at + 2 + tag.len());
        let after = text.as_bytes().get(at + 2 + tag.len());
        if name.is_some_and(|n| n.eq_ignore_ascii_case(tag.as_bytes()))
            && after.is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        {
            return Some(at);
        }
        from = at + 2;
    }
    None
}

impl<'a> Tokens<'a> {
    pub(super) fn new(page: &'a str) -> Self {
        let mut end = page.len().min(MAX_PAGE);
        while !page.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            rest: &page[..end],
            raw: None,
        }
    }

    /// The attributes of a tag up to its `>`; nothing when the page ends before it.
    fn attributes(&mut self) -> Option<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> = Vec::new();
        let space = |c: char| c.is_ascii_whitespace();
        loop {
            self.rest = self.rest.trim_start_matches(|c| space(c) || c == '/');
            if let Some(after) = self.rest.strip_prefix('>') {
                self.rest = after;
                return Some(out);
            }
            // A `=` at the start belongs to the name.
            let first = self.rest.chars().next()?.len_utf8();
            let len = self.rest[first..].find(|c| space(c) || "/>=".contains(c))? + first;
            let name = self.rest[..len].to_ascii_lowercase();
            self.rest = self.rest[len..].trim_start_matches(space);
            let mut value = "";
            if let Some(after) = self.rest.strip_prefix('=') {
                let after = after.trim_start_matches(space);
                let quote = after.chars().next().filter(|c| "\"'".contains(*c));
                let start = usize::from(quote.is_some());
                let end = match quote {
                    Some(q) => after[start..].find(q)?,
                    None => after.find(|c| space(c) || c == '>')?,
                };
                value = &after[start..start + end];
                self.rest = &after[start + end + start..];
            }
            if out.len() < MAX_ATTRS && out.iter().all(|(known, _)| *known != name) {
                out.push((name, entities::decode(value, true)));
            }
        }
    }

    fn tag(&mut self) -> Option<Token> {
        let ends = self.rest.starts_with("</");
        self.rest = &self.rest[1 + usize::from(ends)..];
        let len = self
            .rest
            .find(|c: char| c.is_ascii_whitespace() || "/>".contains(c))?;
        let name = self.rest[..len].to_ascii_lowercase();
        self.rest = &self.rest[len..];
        let attrs = self.attributes()?;
        if ends {
            return Some(Token::End(name));
        }
        if is_raw(&name) || is_text_only(&name) {
            self.raw = Some(name.clone());
        }
        Some(Token::Start(name, attrs))
    }

    /// `<!…>` and `<?…>`.
    fn declaration(&mut self) -> Option<Token> {
        if let Some(after) = self.rest.strip_prefix("<!--") {
            let empty = after.strip_prefix('>').or_else(|| after.strip_prefix("->"));
            self.rest = empty.or_else(|| after.split_once("-->").map(|(_, r)| r))?;
            return None;
        }
        let (inner, after) = self.rest.split_once('>')?;
        self.rest = after;
        let inner = inner.to_ascii_lowercase();
        let doctype = inner.strip_prefix("<!doctype")?;
        let old = [
            "html 3",
            "html 4.0 transitional",
            "html 4.0 frameset",
            "html 2",
        ];
        let no_address = !doctype.contains("http://") && doctype.contains("html 4.01 ");
        let loose = doctype.contains("transitional") || doctype.contains("frameset");
        Some(Token::Doctype(
            doctype.split_whitespace().next() != Some("html")
                || old.iter().any(|o| doctype.contains(o))
                || (no_address && loose),
        ))
    }
}

impl Iterator for Tokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            if let Some(tag) = self.raw.take() {
                let end = Some(tag.as_str()).filter(|t| *t != "plaintext");
                let end = end.and_then(|t| end_of_raw(self.rest, t));
                let (text, after) = self.rest.split_at(end.unwrap_or(self.rest.len()));
                self.rest = after;
                if !text.is_empty() {
                    let decoded = is_text_only(&tag).then(|| entities::decode(text, false));
                    return Some(Token::Text(decoded.unwrap_or_else(|| text.to_string())));
                }
                continue;
            }
            let mut after = self.rest.chars();
            let is_tag = after.next() == Some('<');
            let second = after.next();
            let third = after.next();
            let token = match (is_tag, second) {
                (true, Some(c)) if c.is_ascii_alphabetic() => self.tag(),
                (true, Some('/')) if third.is_some_and(|c| c.is_ascii_alphabetic()) => self.tag(),
                (true, Some('!' | '?')) => {
                    let before = self.rest.len();
                    let token = self.declaration();
                    if token.is_none() && self.rest.len() < before {
                        continue;
                    }
                    token
                }
                (true, Some('/')) if third.is_some() => {
                    self.rest = self.rest.split_once('>').map_or("", |(_, r)| r);
                    continue;
                }
                _ => {
                    let from = usize::from(is_tag);
                    let end = self.rest[from..].find('<').map(|e| e + from);
                    let (text, after) = self.rest.split_at(end.unwrap_or(self.rest.len()));
                    self.rest = after;
                    return Some(Token::Text(entities::decode(text, false)));
                }
            };
            if token.is_none() {
                // The page ends inside a tag: the browser drops it.
                self.rest = "";
            }
            return token;
        }
    }
}
