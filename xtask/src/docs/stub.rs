//! Reads `sdk/python/cs16.pyi`: its classes, fields, functions and what their docstrings say.

use super::docstring::{Doc, to_the_left};

#[derive(Debug, Default)]
pub struct Stub {
    pub classes: Vec<Class>,
    /// `Vec3 = Tuple[float, float, float]`
    pub aliases: Vec<(String, String)>,
    /// `mod: Mod`
    pub vars: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Class {
    pub name: String,
    pub doc: Doc,
    pub members: Vec<Member>,
}

#[derive(Debug)]
pub struct Member {
    pub name: String,
    pub doc: Doc,
    pub kind: Kind,
}

#[derive(Debug)]
pub enum Kind {
    Field {
        ty: String,
        value: Option<String>,
    },
    /// More than one with `@overload`.
    Function(Vec<Signature>),
}

#[derive(Debug, Default, Clone)]
pub struct Signature {
    pub params: Vec<Param>,
    pub returns: String,
}

#[derive(Debug, Default, Clone)]
pub struct Param {
    /// With its stars; `*` and `/` stand alone.
    pub name: String,
    pub ty: String,
    pub default: String,
}

impl Param {
    /// Without stars, and nothing for a lone `*` or `/`.
    pub fn bare(&self) -> &str {
        self.name.trim_start_matches('*').trim_matches('/')
    }
}

impl Class {
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|member| member.name == name)
    }
}

impl Stub {
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut lines = Lines {
            all: source.lines().collect(),
            at: 0,
        };
        let mut stub = Self::default();
        // The docstring of the file.
        lines.docstring()?;
        while let Some(line) = lines.peek() {
            let deep = line.len() - line.trim_start().len();
            if deep > 0 && !stub.classes.is_empty() {
                lines.class_line(stub.classes.last_mut().expect("a class"))?;
            } else if line.starts_with("class ") {
                let head = lines.logical()?;
                let class = class_head(&head).ok_or_else(|| lines.wrong("class", &head))?;
                stub.classes.push(class);
                if head.ends_with(':') {
                    let doc = lines.docstring()?;
                    stub.classes.last_mut().expect("just pushed").doc = Doc::parse(&doc);
                }
            } else {
                let line = lines.logical()?;
                if let Some((name, value)) = line.split_once(" = ") {
                    stub.aliases.push((name.into(), value.into()));
                } else if let Some((name, ty)) = line.split_once(": ") {
                    stub.vars.push((name.into(), ty.into()));
                }
            }
        }
        Ok(stub)
    }
}

/// `class Name(Base, Other):` or `class Name: ...`
fn class_head(line: &str) -> Option<Class> {
    let rest = line.strip_prefix("class ")?;
    let end = rest.find(['(', ':'])?;
    Some(Class {
        name: rest[..end].trim().into(),
        doc: Doc::default(),
        members: Vec::new(),
    })
}

struct Lines<'a> {
    all: Vec<&'a str>,
    at: usize,
}

impl<'a> Lines<'a> {
    /// The next line with something on it.
    fn peek(&mut self) -> Option<&'a str> {
        while self.all.get(self.at).is_some_and(|l| l.trim().is_empty()) {
            self.at += 1;
        }
        self.all.get(self.at).copied()
    }

    fn wrong(&self, what: &str, line: &str) -> String {
        format!("line {} of the stub: cannot read {what} `{line}`", self.at)
    }

    /// One statement, whose brackets may go over several lines, without its comment.
    fn logical(&mut self) -> Result<String, String> {
        let mut out = String::new();
        let mut open = 0;
        let start = self.at;
        while let Some(line) = self.all.get(self.at) {
            self.at += 1;
            let line = without_comment(line).trim();
            open += depth(line);
            if !out.is_empty() && !line.is_empty() && !out.ends_with(['(', '[']) {
                out.push(' ');
            }
            out.push_str(line);
            if open <= 0 {
                return Ok(out);
            }
        }
        Err(format!("line {start} of the stub: a bracket stays open"))
    }

    /// The string that stands alone on the next lines, or nothing.
    fn docstring(&mut self) -> Result<String, String> {
        let Some(line) = self.peek() else {
            return Ok(String::new());
        };
        let Some(first) = line.trim_start().strip_prefix("\"\"\"") else {
            return Ok(String::new());
        };
        self.at += 1;
        if let Some(end) = first.find("\"\"\"") {
            return Ok(unescape(&first[..end]));
        }
        let start = self.at;
        let mut rest = Vec::new();
        while let Some(line) = self.all.get(self.at) {
            self.at += 1;
            if let Some(end) = line.find("\"\"\"") {
                rest.push(&line[..end]);
                let empty = rest.iter().take_while(|l| l.trim().is_empty()).count();
                let rest = to_the_left(&rest.join("\n"));
                let text = format!("{}\n{}{rest}", first.trim(), "\n".repeat(empty));
                return Ok(unescape(text.trim()));
            }
            rest.push(line);
        }
        Err(format!("line {start} of the stub: a docstring has no end"))
    }

    /// The next statement in a class.
    fn class_line(&mut self, class: &mut Class) -> Result<(), String> {
        let line = self.peek().expect("only called with a line").trim();
        if line.starts_with('#') {
            return self.commented_fields(class);
        }
        if line.starts_with('@') || line == "..." {
            self.at += 1;
            return Ok(());
        }
        if line.starts_with("def ") {
            return self.function(class);
        }
        self.field(class, "")
    }

    /// A comment that stands above fields is about all of them, up to an empty line or the next
    /// comment. What a field says itself counts more.
    fn commented_fields(&mut self, class: &mut Class) -> Result<(), String> {
        let mut words = Vec::new();
        while let Some(line) = self.all.get(self.at)
            && let Some(comment) = line.trim().strip_prefix('#')
        {
            words.push(comment.trim());
            self.at += 1;
        }
        let comment = words.join(" ");
        while let Some(line) = self.all.get(self.at)
            && is_field(line.trim())
        {
            self.field(class, &comment)?;
        }
        Ok(())
    }

    /// `name: type = value  # comment`, and a string on the next line.
    fn field(&mut self, class: &mut Class, comment: &str) -> Result<(), String> {
        let raw = self.all[self.at];
        let behind = raw[without_comment(raw).len()..].trim_start_matches('#');
        let line = self.logical()?;
        let (name, rest) = line
            .split_once(':')
            .filter(|_| is_field(&line))
            .ok_or_else(|| self.wrong("the field", &line))?;
        let (ty, value) = match rest.split_once(" = ") {
            Some((ty, value)) => (ty, Some(value.trim().to_string())),
            None => (rest, None),
        };
        let own = match self.all.get(self.at) {
            Some(next) if next.trim_start().starts_with("\"\"\"") => self.docstring()?,
            _ if behind.trim().is_empty() => comment.to_string(),
            _ => behind.trim().to_string(),
        };
        class.members.push(Member {
            name: name.trim().into(),
            doc: Doc::parse(&own),
            kind: Kind::Field {
                ty: clean_type(ty),
                value,
            },
        });
        Ok(())
    }

    fn function(&mut self, class: &mut Class) -> Result<(), String> {
        let head = self.logical()?;
        let (name, signature) = signature(&head).ok_or_else(|| self.wrong("function", &head))?;
        let doc = match head.ends_with(':') {
            true => Doc::parse(&self.docstring()?),
            false => Doc::default(),
        };
        if let Some(there) = class.members.iter_mut().find(|m| m.name == name)
            && let Kind::Function(all) = &mut there.kind
        {
            all.push(signature);
            if there.doc.is_empty() {
                there.doc = doc;
            }
            return Ok(());
        }
        class.members.push(Member {
            name,
            doc,
            kind: Kind::Function(vec![signature]),
        });
        Ok(())
    }
}

fn is_field(line: &str) -> bool {
    let end = line.find(|c: char| !c.is_alphanumeric() && c != '_');
    end.is_some_and(|end| end > 0 && line[end..].starts_with(':'))
}

/// `def name(self, a: int = 1) -> bool: ...`
fn signature(line: &str) -> Option<(String, Signature)> {
    let rest = line.strip_prefix("def ")?;
    let (name, rest) = rest.split_once('(')?;
    let close = closing(rest)?;
    let (inside, after) = (&rest[..close], &rest[close + 1..]);
    let after = after.trim().trim_end_matches("...").trim_end();
    let returns = after.strip_suffix(':')?.trim();
    let returns = clean_type(returns.strip_prefix("->").unwrap_or("None"));
    let mut params = Vec::new();
    for part in split_top(inside, ',') {
        let part = part.trim();
        if part.is_empty() || part == "self" {
            continue;
        }
        let (left, default) = match split_top(part, '=').as_slice() {
            [left, default] => (left.trim(), default.trim().to_string()),
            _ => (part, String::new()),
        };
        let (name, ty) = left.split_once(':').unwrap_or((left, ""));
        params.push(Param {
            name: name.trim().into(),
            ty: clean_type(ty),
            default,
        });
    }
    Some((name.trim().into(), Signature { params, returns }))
}

/// Types as a reader wants them: without quotes and `builtins.`.
fn clean_type(ty: &str) -> String {
    ty.trim().replace("builtins.", "").replace('"', "")
}

/// Where the bracket that is open before `text` closes.
pub fn closing(text: &str) -> Option<usize> {
    let mut open = 1;
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => open += 1,
            (None, ')' | ']' | '}') => {
                open -= 1;
                if open == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits at `by` where no bracket and no string is open.
pub fn split_top(text: &str, by: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut open, mut start, mut quote) = (0, 0, None);
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => open += 1,
            (None, ')' | ']' | '}') => open -= 1,
            (None, c) if c == by && open == 0 => {
                parts.push(&text[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn depth(line: &str) -> i32 {
    let mut open = 0;
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => open += 1,
            (None, ')' | ']' | '}') => open -= 1,
            _ => {}
        }
    }
    open
}

fn without_comment(line: &str) -> &str {
    let mut quote = None;
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '#') => return &line[..at],
            _ => {}
        }
    }
    line
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(c @ ('\\' | '"' | '\'')) => out.push(c),
            Some('\n') => {}
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##""""The file.

More of it.
"""

import builtins

Vec3 = Tuple[float, float, float]


class Color:
    """Codes for the chat."""

    GREEN: str = "\x04"  # green, for "#1"
    BITS: int = 1 << 3


class _Empty: ...


class Zone(
    _Empty,
    Other,
):
    """Places with one name.

    They know who is in them.
    """

    name: str
    # Two numbers,
    # one after the other.
    low: Optional["Entity"]
    high: "builtins.int"

    alone: int
    """What it says itself."""

    def __init__(self, name: str = "a,b", /, **more: Union[int, str]) -> None: ...
    @overload
    def get(self, key: None) -> str: ...
    @overload
    def get(
        self, key: "Zone", *, words: Sequence[str] = ("x", "y")
    ) -> Optional[dict[str, Any]]: ...
    def add(self, center: Vec3, radius: float) -> int:
        """Makes a round place \\ here.

        Args:
            center: the middle
            radius: how far
        Example:
            zone.add((0, 0, 0), 64)
        """
        ...


mod: Mod
"##;

    #[test]
    fn a_stub_is_read_with_all_its_forms() {
        let stub = Stub::parse(SAMPLE).expect("readable");
        assert_eq!(stub.aliases.len(), 1);
        assert_eq!(stub.vars, [("mod".to_string(), "Mod".to_string())]);
        let names: Vec<_> = stub.classes.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Color", "_Empty", "Zone"]);

        let green = &stub.classes[0].members[0];
        let Kind::Field { ty, value } = &green.kind else {
            panic!("a field");
        };
        assert_eq!((ty.as_str(), value.as_deref()), ("str", Some("\"\\x04\"")));
        assert_eq!(green.doc.text, ["green, for \"#1\""]);

        let zone = &stub.classes[2];
        assert_eq!(zone.doc.text.len(), 2);
        assert!(zone.member("name").expect("there").doc.is_empty());
        let low = zone.member("low").expect("there");
        assert_eq!(low.doc.text, ["Two numbers, one after the other."]);
        assert_eq!(low.doc, zone.member("high").expect("there").doc);
        let alone = zone.member("alone").expect("there");
        assert_eq!(alone.doc.text, ["What it says itself."]);

        let Kind::Function(new) = &zone.member("__init__").expect("there").kind else {
            panic!("a function");
        };
        let names: Vec<_> = new[0].params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["name", "/", "**more"]);
        assert_eq!(new[0].params[0].default, "\"a,b\"");
        let Kind::Function(get) = &zone.member("get").expect("there").kind else {
            panic!("a function");
        };
        assert_eq!(get.len(), 2);
        assert_eq!(get[1].params[0].ty, "Zone");
        assert_eq!(get[1].params[2].default, "(\"x\", \"y\")");
        assert_eq!(get[1].returns, "Optional[dict[str, Any]]");
        let add = zone.member("add").expect("there");
        assert_eq!(add.doc.text, ["Makes a round place \\ here."]);
        assert_eq!(add.doc.args.len(), 2);
        assert_eq!(add.doc.example, "zone.add((0, 0, 0), 64)");
    }

    #[test]
    fn a_broken_stub_says_where() {
        let error = Stub::parse("class A:\n    def x(self,\n").expect_err("broken");
        assert!(error.contains("line 1"), "{error}");
    }
}
