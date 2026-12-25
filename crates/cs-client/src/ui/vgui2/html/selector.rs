//! Selectors and rules of a style sheet.

use super::css::{Decl, declarations, number};

/// More rules than any real page has.
const MAX_RULES: usize = 512;
/// Parts of one selector.
const MAX_PARTS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pseudo {
    Hover,
    Link,
    Nth(i32, i32),
    Last,
    /// One that never fits here.
    Never,
}

/// The tests on one element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, Option<String>)>,
    pub pseudo: Vec<Pseudo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Inside,
    Child,
    Next,
    Later,
}

/// The element itself first, then what has to be around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Selector {
    pub parts: Vec<(Step, Compound)>,
    pub weight: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rule {
    pub selectors: Vec<Selector>,
    /// The declaration and whether it is `!important`.
    pub decls: Vec<(Decl, bool)>,
}

/// `odd`, `even`, `3`, `2n+1`.
fn nth(text: &str) -> Option<Pseudo> {
    let text: String = text.to_ascii_lowercase().split_whitespace().collect();
    let whole = |t: &str| number(t).map(|n| n as i32);
    Some(match text.as_str() {
        "odd" => Pseudo::Nth(2, 1),
        "even" => Pseudo::Nth(2, 0),
        _ => match text.split_once('n') {
            None => Pseudo::Nth(0, whole(&text)?),
            Some((step, first)) => {
                let step = match step {
                    "" | "+" => 1,
                    "-" => -1,
                    other => whole(other)?,
                };
                Pseudo::Nth(step, if first.is_empty() { 0 } else { whole(first)? })
            }
        },
    })
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// The tests on one element, with the rest of the text.
fn compound(text: &str) -> Option<(Compound, u32, &str)> {
    let mut out = Compound::default();
    let (mut weight, mut rest) = (0, text);
    let name = |text: &'_ str| text.len() - text.trim_start_matches(is_name).len();
    loop {
        let first = rest.chars().next();
        let mark = first.filter(|c| ".#:[*".contains(*c));
        if mark.is_some() {
            rest = &rest[1..];
        }
        let len = name(rest);
        match mark {
            Some('*') => continue,
            Some('[') => {
                let (inner, after) = rest.split_once(']')?;
                let (key, value) = match inner.split_once('=') {
                    Some((key, value)) => (key, Some(value.trim().trim_matches(['"', '\'']))),
                    None => (inner, None),
                };
                let key = key.trim().to_ascii_lowercase();
                // `~=`, `^=` and the like are not known here.
                if !key.chars().all(is_name) {
                    return None;
                }
                out.attrs.push((key, value.map(str::to_string)));
                weight += 0x100;
                rest = after;
                continue;
            }
            None if first.is_none_or(|c| !is_name(c)) => break,
            None if weight > 0 || out.tag.is_some() => return None,
            _ if len == 0 && !rest.starts_with(':') => return None,
            _ => {}
        }
        let (word, after) = rest.split_at(len);
        rest = after;
        match mark {
            Some('.') => out.classes.push(word.to_string()),
            Some('#') => out.id = Some(word.to_string()),
            None => out.tag = Some(word.to_ascii_lowercase()),
            _ => {
                let argument = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
                    Some((argument, after)) => {
                        rest = after;
                        Some(argument)
                    }
                    None => None,
                };
                rest = rest.strip_prefix(':').unwrap_or(rest);
                out.pseudo.push(match word.to_ascii_lowercase().as_str() {
                    "hover" => Pseudo::Hover,
                    "link" => Pseudo::Link,
                    "first-child" => Pseudo::Nth(0, 1),
                    "last-child" => Pseudo::Last,
                    "nth-child" => nth(argument?)?,
                    _ => Pseudo::Never,
                });
            }
        }
        weight += match mark {
            Some('#') => 0x1_0000,
            None => 1,
            _ => 0x100,
        };
    }
    (rest.len() < text.len()).then_some((out, weight, rest))
}

fn selector(text: &str) -> Option<Selector> {
    let (mut parts, mut weight) = (Vec::new(), 0);
    let (mut step, mut rest) = (Step::Inside, text.trim());
    while !rest.is_empty() {
        let (part, w, after) = compound(rest)?;
        weight += w;
        parts.push((step, part));
        let next = after.trim_start();
        let sign = match next.chars().next() {
            Some('>') => Some(Step::Child),
            Some('+') => Some(Step::Next),
            Some('~') => Some(Step::Later),
            _ if next.len() == after.len() && !next.is_empty() => return None,
            _ => None,
        };
        step = sign.unwrap_or(Step::Inside);
        rest = if sign.is_some() {
            next[1..].trim_start()
        } else {
            next
        };
        if sign.is_some() && rest.is_empty() {
            return None;
        }
    }
    if parts.is_empty() || parts.len() > MAX_PARTS {
        return None;
    }
    // Each part keeps how it hangs on the one before; from the right that is how to go on.
    parts.reverse();
    Some(Selector { parts, weight })
}

/// Whether this is the start of an `@media` that counts in a window.
fn is_for_screens(head: &str) -> bool {
    let head = head.to_ascii_lowercase();
    head.strip_prefix("@media").is_some_and(|media| {
        media.split(',').any(|medium| {
            let medium = medium.trim_start().trim_start_matches("only ");
            medium.is_empty() || ["all", "screen", "("].iter().any(|m| medium.starts_with(m))
        })
    })
}

/// What follows the braces that `text` starts with.
fn after_block(text: &str) -> &str {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return &text[at + 1..],
            '}' => depth -= 1,
            _ => {}
        }
    }
    ""
}

/// The rules of a style sheet.
pub(super) fn sheet(text: &str, quirks: bool) -> Vec<Rule> {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        clean.push_str(&rest[..at]);
        clean.push(' ');
        rest = rest[at + 2..].split_once("*/").map_or("", |(_, r)| r);
    }
    clean.push_str(rest);
    let clean = clean.replace("<!--", " ").replace("-->", " ");
    let mut out = Vec::new();
    let mut rest = clean.as_str();
    while out.len() < MAX_RULES {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '}');
        let Some(brace) = rest.find('{') else { break };
        if rest.starts_with('@') {
            // The rules for screens are read as if they stood alone; the others are passed over.
            let line_end = rest.find(';').filter(|end| *end < brace);
            rest = match line_end {
                Some(end) => &rest[end + 1..],
                None if is_for_screens(&rest[..brace]) => &rest[brace + 1..],
                None => after_block(&rest[brace..]),
            };
            continue;
        }
        let (head, body) = (&rest[..brace], &rest[brace + 1..]);
        let (body, after) = body.split_once('}').unwrap_or((body, ""));
        rest = after;
        // One wrong selector makes the whole rule void.
        let selectors: Option<Vec<_>> = head.split(',').map(selector).collect();
        if let Some(selectors) = selectors {
            let decls = declarations(body, quirks);
            out.push(Rule { selectors, decls });
        }
    }
    out
}
