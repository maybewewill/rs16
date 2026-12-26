//! A backtracking matcher for the PCRE syntax that `regex.inc` promises. The program is a list
//! of steps and all its stacks are on the heap, so no pattern and no text can overflow the
//! server's stack.

use std::sync::Arc;
use std::sync::OnceLock;

use crate::containers::Handles;
use crate::natives::AmxxHostState;
use crate::strings::category_ranges;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

/// `PCRE_*` flags of `regex.inc`.
mod flag {
    pub(super) const CASELESS: i32 = 0x1;
    pub(super) const MULTILINE: i32 = 0x2;
    pub(super) const DOTALL: i32 = 0x4;
    pub(super) const EXTENDED: i32 = 0x8;
    pub(super) const ANCHORED: i32 = 0x10;
    pub(super) const DOLLAR_ENDONLY: i32 = 0x20;
    pub(super) const UNGREEDY: i32 = 0x200;
    pub(super) const NOTEMPTY: i32 = 0x400;
    pub(super) const UTF8: i32 = 0x800;
    pub(super) const NEVER_UTF: i32 = 0x1_0000;
    pub(super) const FIRSTLINE: i32 = 0x4_0000;
    pub(super) const DUPNAMES: i32 = 0x8_0000;
    pub(super) const NEWLINE_MASK: i32 = 0x70_0000;
    pub(super) const NEWLINE_CR: i32 = 0x10_0000;
    pub(super) const NEWLINE_LF: i32 = 0x20_0000;
    pub(super) const NEWLINE_CRLF: i32 = 0x30_0000;
    pub(super) const UCP: i32 = 0x2000_0000;
}

/// `REGEX_ERROR_*` of `regex.inc`.
const MATCH_LIMIT: i32 = -8;
const BAD_UTF8: i32 = -10;
const RECURSION_LIMIT: i32 = -21;

const MAX_STEPS: u32 = 10_000_000;
const MAX_STACK: usize = 1_000_000;
const MAX_OPS: usize = 100_000;
const MAX_NESTING: usize = 100;
/// Calls inside of calls, `(?R)`.
const MAX_CALLS: usize = 1000;
const MAX_REPEAT: u32 = 65_535;
const NONE: usize = usize::MAX;

/// What is wrong with a pattern, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PatternError {
    text: &'static str,
    offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Digit,
    Space,
    Word,
    HorizontalSpace,
    VerticalSpace,
}

#[derive(Debug, Clone)]
enum Item {
    Range(u32, u32),
    Class(Class, bool),
    /// A Unicode property and whether it is negated.
    Property(Arc<[(char, char)]>, bool),
}

#[derive(Debug, Clone, Default)]
struct Set {
    items: Vec<Item>,
    negated: bool,
    caseless: bool,
}

#[derive(Debug, Clone)]
enum GroupRef {
    Number(usize),
    Name(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    TextStart,
    LineStart,
    /// `$`: the end, or before a last newline.
    End,
    LineEnd,
    /// `\z`
    VeryEnd,
    SearchStart,
    WordEdge,
    NoWordEdge,
}

#[derive(Debug, Clone)]
enum Condition {
    Group(GroupRef),
    Recursion,
    Look(Box<Node>),
    Never,
}

#[derive(Debug, Clone)]
enum Node {
    Char(u32, bool),
    /// `.`; the flag lets it match a newline.
    Any(bool),
    Set(Arc<Set>),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Group(usize, Box<Node>),
    Atomic(Box<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        possessive: bool,
    },
    Look {
        ahead: bool,
        negated: bool,
        node: Box<Node>,
    },
    Cond(Condition, Box<Node>, Box<Node>),
    Place(Place),
    Back(GroupRef, bool),
    Call(GroupRef),
    /// `\K`
    Keep,
    /// `\R`
    Newline,
}

struct Parser<'p> {
    text: &'p [u8],
    at: usize,
    flags: i32,
    groups: usize,
    names: Vec<(Vec<u8>, usize)>,
    depth: usize,
}

type Parse<T> = Result<T, PatternError>;

impl Parser<'_> {
    fn error<T>(&self, text: &'static str) -> Parse<T> {
        Err(PatternError {
            text,
            offset: self.at,
        })
    }

    fn has(&self, flag: i32) -> bool {
        self.flags & flag != 0
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, what: &[u8]) -> bool {
        let found = self.text[self.at..].starts_with(what);
        if found {
            self.at += what.len();
        }
        found
    }

    /// The next character (a whole one with `PCRE_UTF8`).
    fn next(&mut self) -> Option<u32> {
        let (c, n) = decode(self.text, self.at, self.has(flag::UTF8))?;
        self.at += n;
        Some(c)
    }

    fn until(&mut self, end: &[u8]) -> Option<Vec<u8>> {
        let rest = &self.text[self.at..];
        let n = rest.windows(end.len()).position(|w| w == end)?;
        self.at += n + end.len();
        Some(rest[..n].to_vec())
    }

    fn name(&mut self, end: &[u8]) -> Parse<Vec<u8>> {
        match self.until(end) {
            Some(n)
                if !n.is_empty()
                    && n.len() <= 32
                    && !n[0].is_ascii_digit()
                    && n.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') =>
            {
                Ok(n)
            }
            _ => self.error("syntax error in subpattern name (missing terminator)"),
        }
    }

    fn number(&mut self) -> Option<u32> {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let digits = std::str::from_utf8(&self.text[from..self.at]).ok()?;
        digits.parse().ok()
    }

    /// Blanks and comments of `PCRE_EXTENDED`, and `(?#...)`.
    fn skip_comments(&mut self) -> Parse<()> {
        loop {
            if self.eat(b"(?#") {
                if self.until(b")").is_none() {
                    return self.error("missing ) after comment");
                }
            } else if self.has(flag::EXTENDED)
                && self
                    .peek()
                    .is_some_and(|c| c.is_ascii_whitespace() || c == 11)
            {
                self.at += 1;
            } else if self.has(flag::EXTENDED) && self.peek() == Some(b'#') {
                if self.until(b"\n").is_none() {
                    self.at = self.text.len();
                }
            } else {
                return Ok(());
            }
        }
    }

    fn alternatives(&mut self) -> Parse<Node> {
        let flags = self.flags;
        let mut all = vec![self.sequence()?];
        while self.eat(b"|") {
            all.push(self.sequence()?);
        }
        self.flags = flags;
        Ok(match all.len() {
            1 => all.swap_remove(0),
            _ => Node::Alt(all),
        })
    }

    fn sequence(&mut self) -> Parse<Node> {
        let mut list = Vec::new();
        loop {
            self.skip_comments()?;
            if matches!(self.peek(), None | Some(b'|' | b')')) {
                return Ok(Node::Cat(list));
            }
            if self.eat(b"\\Q") {
                let quoted = self.until(b"\\E").unwrap_or_else(|| {
                    let rest = self.text[self.at..].to_vec();
                    self.at = self.text.len();
                    rest
                });
                let mut at = 0;
                while let Some((c, n)) = decode(&quoted, at, self.has(flag::UTF8)) {
                    list.push(Node::Char(c, self.has(flag::CASELESS)));
                    at += n;
                }
                if let Some(last) = list.pop() {
                    let last = self.repeats(last)?;
                    list.push(last);
                }
            } else if !self.eat(b"\\E")
                && let Some(node) = self.atom()?
            {
                let node = self.repeats(node)?;
                list.push(node);
            }
        }
    }

    fn repeats(&mut self, mut node: Node) -> Parse<Node> {
        for _ in 0..4 {
            self.skip_comments()?;
            let (min, max) = match self.peek() {
                Some(b'*') => (0, None),
                Some(b'+') => (1, None),
                Some(b'?') => (0, Some(1)),
                Some(b'{') => {
                    let from = self.at;
                    self.at += 1;
                    let min = self.number();
                    let max = if self.eat(b",") {
                        if self.peek() == Some(b'}') {
                            None
                        } else {
                            self.number()
                        }
                    } else {
                        min
                    };
                    let open = self.text[self.at - 1] == b',';
                    match (min, max, self.peek()) {
                        (Some(min), max, Some(b'}')) if max.is_some() || open => {
                            if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
                                return self.error("number too big in {} quantifier");
                            }
                            if max.is_some_and(|m| m < min) {
                                return self.error("numbers out of order in {} quantifier");
                            }
                            (min, max)
                        }
                        _ => {
                            // No quantifier: the brace stands for itself.
                            self.at = from;
                            return Ok(node);
                        }
                    }
                }
                _ => return Ok(node),
            };
            self.at += 1;
            let possessive = self.eat(b"+");
            let lazy = !possessive && self.eat(b"?");
            node = Node::Repeat {
                node: Box::new(node),
                min,
                max,
                greedy: lazy == self.has(flag::UNGREEDY),
                possessive,
            };
        }
        self.error("nothing to repeat")
    }

    fn atom(&mut self) -> Parse<Option<Node>> {
        let caseless = self.has(flag::CASELESS);
        let Some(c) = self.next() else {
            return Ok(None);
        };
        Ok(Some(match u8::try_from(c).unwrap_or(0) {
            b'(' => return self.group(),
            b'[' => self.set()?,
            b'.' => Node::Any(self.has(flag::DOTALL)),
            b'^' if self.has(flag::MULTILINE) => Node::Place(Place::LineStart),
            b'^' => Node::Place(Place::TextStart),
            b'$' if self.has(flag::MULTILINE) => Node::Place(Place::LineEnd),
            b'$' if self.has(flag::DOLLAR_ENDONLY) => Node::Place(Place::VeryEnd),
            b'$' => Node::Place(Place::End),
            b'*' | b'+' | b'?' => {
                self.at -= 1;
                return self.error("nothing to repeat");
            }
            b'\\' => self.escape()?,
            _ => Node::Char(c, caseless),
        }))
    }

    fn close(&mut self) -> Parse<()> {
        if self.eat(b")") {
            Ok(())
        } else {
            self.error("missing )")
        }
    }

    fn capture(&mut self, name: Option<Vec<u8>>) -> Parse<Node> {
        self.groups += 1;
        let number = self.groups;
        if let Some(name) = name {
            if !self.has(flag::DUPNAMES) && self.names.iter().any(|n| n.0 == name) {
                return self.error("two named subpatterns have the same name");
            }
            self.names.push((name, number));
        }
        let node = self.alternatives()?;
        self.close()?;
        Ok(Node::Group(number, Box::new(node)))
    }

    fn look(&mut self, ahead: bool, negated: bool) -> Parse<Node> {
        let node = Box::new(self.alternatives()?);
        self.close()?;
        Ok(Node::Look {
            ahead,
            negated,
            node,
        })
    }

    /// Every way from the parser back into itself goes through here, so the depth is counted
    /// here: a pattern from a plugin must not take the stack of the server.
    fn group(&mut self) -> Parse<Option<Node>> {
        self.depth += 1;
        if self.depth >= MAX_NESTING {
            return self.error("parentheses are too deeply nested");
        }
        let node = self.inside_group()?;
        self.depth -= 1;
        Ok(node)
    }

    fn inside_group(&mut self) -> Parse<Option<Node>> {
        if self.eat(b"*") {
            return self.error("(*VERB) not recognized or malformed");
        }
        if !self.eat(b"?") {
            return self.capture(None).map(Some);
        }
        for (start, ahead, negated) in [
            (&b"="[..], true, false),
            (b"!", true, true),
            (b"<=", false, false),
            (b"<!", false, true),
        ] {
            if self.eat(start) {
                return self.look(ahead, negated).map(Some);
            }
        }
        if self.eat(b"P=") {
            let name = self.name(b")")?;
            return Ok(Some(Node::Back(
                GroupRef::Name(name),
                self.has(flag::CASELESS),
            )));
        }
        if self.eat(b"P>") || self.eat(b"&") {
            return Ok(Some(Node::Call(GroupRef::Name(self.name(b")")?))));
        }
        for (start, end) in [(&b"<"[..], b">"), (b"P<", b">"), (b"'", b"'")] {
            if self.eat(start) {
                let name = self.name(end)?;
                return self.capture(Some(name)).map(Some);
            }
        }
        if self.eat(b">") {
            let node = self.alternatives()?;
            self.close()?;
            return Ok(Some(Node::Atomic(Box::new(node))));
        }
        if self.eat(b"|") {
            return self.branch_reset().map(Some);
        }
        if self.eat(b"(") {
            return self.conditional().map(Some);
        }
        if self.eat(b"R)") {
            return Ok(Some(Node::Call(GroupRef::Number(0))));
        }
        if self.peek().is_some_and(|c| c.is_ascii_digit())
            || matches!(
                self.text.get(self.at..self.at + 2),
                Some([b'+' | b'-', b'0'..=b'9'])
            )
        {
            let target = self.relative()?;
            self.close()?;
            return Ok(Some(Node::Call(GroupRef::Number(target))));
        }
        self.options()
    }

    /// A group number, `+n` and `-n` counted from here.
    fn relative(&mut self) -> Parse<usize> {
        let sign = self.peek().filter(|c| b"+-".contains(c));
        self.at += usize::from(sign.is_some());
        let n = self.number().unwrap_or(0) as usize;
        let target = match sign {
            Some(b'+') => Some(self.groups + n),
            Some(_) => (self.groups + 1).checked_sub(n),
            None => Some(n),
        };
        match target {
            Some(t) if n > 0 || sign.is_none() => Ok(t),
            _ => self.error("reference to non-existent subpattern"),
        }
    }

    /// `(?|a(b)|c(d))`: every branch counts its groups from the same number.
    fn branch_reset(&mut self) -> Parse<Node> {
        let (first, flags) = (self.groups, self.flags);
        let (mut most, mut all) = (first, Vec::new());
        loop {
            self.groups = first;
            all.push(self.sequence()?);
            most = most.max(self.groups);
            if !self.eat(b"|") {
                break;
            }
        }
        self.groups = most;
        self.flags = flags;
        self.close()?;
        Ok(Node::Alt(all))
    }

    fn conditional(&mut self) -> Parse<Node> {
        let condition = if self.peek() == Some(b'?') {
            match self.group()? {
                Some(look @ Node::Look { .. }) => Condition::Look(Box::new(look)),
                _ => return self.error("assertion expected after (?("),
            }
        } else if self.eat(b"R)") {
            Condition::Recursion
        } else if self.eat(b"DEFINE)") {
            Condition::Never
        } else if self.eat(b"<") {
            let name = self.name(b">")?;
            self.close()?;
            Condition::Group(GroupRef::Name(name))
        } else if self.eat(b"'") {
            let name = self.name(b"'")?;
            self.close()?;
            Condition::Group(GroupRef::Name(name))
        } else if self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || b"+-".contains(&c))
        {
            let n = self.relative()?;
            self.close()?;
            Condition::Group(GroupRef::Number(n))
        } else {
            Condition::Group(GroupRef::Name(self.name(b")")?))
        };
        let body = self.alternatives()?;
        self.close()?;
        let (yes, no) = match body {
            Node::Alt(mut both) if both.len() == 2 => {
                let no = both.swap_remove(1);
                (both.swap_remove(0), no)
            }
            Node::Alt(_) => {
                return self.error("conditional group contains more than two branches");
            }
            one => (one, Node::Cat(Vec::new())),
        };
        Ok(Node::Cond(condition, Box::new(yes), Box::new(no)))
    }

    /// `(?i-s)` for the rest of the group, `(?i:...)` for a group of its own.
    fn options(&mut self) -> Parse<Option<Node>> {
        let before = self.flags;
        let mut on = true;
        loop {
            let c = self.peek();
            self.at += 1;
            let flag = match c {
                Some(b'-') => {
                    on = false;
                    continue;
                }
                Some(b'i') => flag::CASELESS,
                Some(b'm') => flag::MULTILINE,
                Some(b's') => flag::DOTALL,
                Some(b'x') => flag::EXTENDED,
                Some(b'U') => flag::UNGREEDY,
                Some(b'J') => flag::DUPNAMES,
                Some(b')') => return Ok(None),
                Some(b':') => {
                    let node = self.alternatives()?;
                    self.flags = before;
                    self.close()?;
                    return Ok(Some(node));
                }
                _ => {
                    self.at = self.at.min(self.text.len());
                    return self.error("unrecognized character after (? or (?-");
                }
            };
            self.flags = if on {
                self.flags | flag
            } else {
                self.flags & !flag
            };
        }
    }

    fn hex(&mut self, most: usize) -> u32 {
        let mut v = 0;
        for _ in 0..most {
            let Some(d) = self.peek().and_then(|c| char::from(c).to_digit(16)) else {
                break;
            };
            v = v * 16 + d;
            self.at += 1;
        }
        v
    }

    fn octal(&mut self, most: usize) -> u32 {
        let mut v = 0;
        for _ in 0..most {
            let Some(d) = self.peek().and_then(|c| char::from(c).to_digit(8)) else {
                break;
            };
            v = v * 8 + d;
            self.at += 1;
        }
        v
    }

    /// Escapes that mean the same inside and outside of a set.
    fn simple_escape(&mut self, c: u8) -> Parse<Option<Item>> {
        let one = |c: u32| Some(Item::Range(c, c));
        Ok(match c {
            b'a' => one(7),
            b'e' => one(27),
            b'f' => one(12),
            b'n' => one(10),
            b'r' => one(13),
            b't' => one(9),
            b'c' => {
                let Some(c) = self.next().filter(|&c| c < 128) else {
                    return self.error("\\c at end of pattern");
                };
                one(u32::from((c as u8).to_ascii_uppercase() ^ 0x40))
            }
            b'x' if self.eat(b"{") => {
                let v = self.hex(6);
                if !self.eat(b"}") {
                    return self.error("missing terminating } for \\x");
                }
                one(v)
            }
            b'x' => one(self.hex(2)),
            b'o' if self.eat(b"{") => {
                let v = self.octal(8);
                if !self.eat(b"}") {
                    return self.error("missing terminating } for \\o");
                }
                one(v)
            }
            b'0' => one(self.octal(2)),
            b'd' => Some(Item::Class(Class::Digit, false)),
            b'D' => Some(Item::Class(Class::Digit, true)),
            b's' => Some(Item::Class(Class::Space, false)),
            b'S' => Some(Item::Class(Class::Space, true)),
            b'w' => Some(Item::Class(Class::Word, false)),
            b'W' => Some(Item::Class(Class::Word, true)),
            b'h' => Some(Item::Class(Class::HorizontalSpace, false)),
            b'H' => Some(Item::Class(Class::HorizontalSpace, true)),
            b'v' => Some(Item::Class(Class::VerticalSpace, false)),
            b'V' => Some(Item::Class(Class::VerticalSpace, true)),
            b'p' | b'P' => {
                let mut name = if self.eat(b"{") {
                    self.until(b"}").unwrap_or_default()
                } else {
                    self.next()
                        .and_then(|c| u8::try_from(c).ok())
                        .into_iter()
                        .collect()
                };
                let mut negated = c == b'P';
                if name.first() == Some(&b'^') {
                    name.remove(0);
                    negated = !negated;
                }
                let name = String::from_utf8_lossy(&name).into_owned();
                let ranges = category_ranges(&name);
                if ranges.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
                {
                    return self.error("unknown property name after \\P or \\p");
                }
                Some(Item::Property(ranges.into(), negated))
            }
            _ => None,
        })
    }

    fn escape(&mut self) -> Parse<Node> {
        let caseless = self.has(flag::CASELESS);
        let Some(c) = self.next() else {
            return self.error("\\ at end of pattern");
        };
        let Ok(b) = u8::try_from(c) else {
            return Ok(Node::Char(c, caseless));
        };
        if let Some(item) = self.simple_escape(b)? {
            return Ok(match item {
                Item::Range(c, _) => Node::Char(c, caseless),
                item => Node::Set(Arc::new(Set {
                    items: vec![item],
                    ..Set::default()
                })),
            });
        }
        Ok(match b {
            b'A' => Node::Place(Place::TextStart),
            b'Z' => Node::Place(Place::End),
            b'z' => Node::Place(Place::VeryEnd),
            b'G' => Node::Place(Place::SearchStart),
            b'b' => Node::Place(Place::WordEdge),
            b'B' => Node::Place(Place::NoWordEdge),
            b'K' => Node::Keep,
            b'R' => Node::Newline,
            b'N' => Node::Any(false),
            b'1'..=b'9' => {
                // More than one digit is a back reference only when there are that many groups.
                self.at -= 1;
                let from = self.at;
                let n = self.number().unwrap_or(u32::MAX) as usize;
                if n < 10 || n <= self.all_groups() {
                    return Ok(Node::Back(GroupRef::Number(n), caseless));
                }
                self.at = from;
                match self.octal(3) {
                    0 if self.at == from => {
                        self.at += 1;
                        Node::Char(c, caseless)
                    }
                    v => Node::Char(v & 0xFF, caseless),
                }
            }
            b'g' => self.g_reference()?,
            b'k' => {
                let ends = [(&b"<"[..], b">"), (b"'", b"'"), (b"{", b"}")];
                let Some(&(_, end)) = ends.iter().find(|e| self.eat(e.0)) else {
                    return self
                        .error("\\k is not followed by a braced, angle-bracketed, or quoted name");
                };
                Node::Back(GroupRef::Name(self.name(end)?), caseless)
            }
            b if b.is_ascii_alphanumeric() && b"CXlLuU".contains(&b) => {
                return self.error("this escape sequence is not supported");
            }
            _ => Node::Char(c, caseless),
        })
    }

    fn g_reference(&mut self) -> Parse<Node> {
        let caseless = self.has(flag::CASELESS);
        for (start, end) in [(&b"<"[..], b">"), (b"'", b"'")] {
            if self.eat(start) {
                if self
                    .peek()
                    .is_some_and(|c| c.is_ascii_digit() || b"+-".contains(&c))
                {
                    let n = self.relative()?;
                    if !self.eat(end) {
                        return self.error("a numbered reference must not be zero");
                    }
                    return Ok(Node::Call(GroupRef::Number(n)));
                }
                return Ok(Node::Call(GroupRef::Name(self.name(end)?)));
            }
        }
        let braces = self.eat(b"{");
        if braces
            && !self
                .peek()
                .is_some_and(|c| c.is_ascii_digit() || b"+-".contains(&c))
        {
            return Ok(Node::Back(GroupRef::Name(self.name(b"}")?), caseless));
        }
        let n = self.relative()?;
        if n == 0 || braces && !self.eat(b"}") {
            return self.error("a numbered reference must not be zero");
        }
        Ok(Node::Back(GroupRef::Number(n), caseless))
    }

    /// How many groups the whole pattern has.
    fn all_groups(&self) -> usize {
        let (mut n, mut i, mut set) = (0, 0, false);
        while i < self.text.len() {
            match self.text[i] {
                b'\\' => i += 1,
                b'[' if !set => {
                    set = true;
                    i += usize::from(self.text.get(i + 1) == Some(&b'^'));
                    i += usize::from(self.text.get(i + 1) == Some(&b']'));
                }
                b']' => set = false,
                b'(' if !set => {
                    let rest = &self.text[i + 1..];
                    let named = [&b"?<"[..], b"?P<", b"?'"]
                        .iter()
                        .any(|s| rest.starts_with(s));
                    let look = rest.starts_with(b"?<=") || rest.starts_with(b"?<!");
                    let plain = !rest.starts_with(b"?") && !rest.starts_with(b"*");
                    n += usize::from(plain || named && !look);
                }
                _ => {}
            }
            i += 1;
        }
        n
    }

    fn set(&mut self) -> Parse<Node> {
        let mut set = Set {
            negated: self.eat(b"^"),
            caseless: self.has(flag::CASELESS),
            items: Vec::new(),
        };
        let mut first = true;
        loop {
            if self.peek() == Some(b']') && !first {
                self.at += 1;
                return Ok(Node::Set(Arc::new(set)));
            }
            first = false;
            if self.eat(b"\\E") || self.eat(b"\\Q") {
                continue;
            }
            let Some(item) = self.set_item(&mut set)? else {
                continue;
            };
            let Item::Range(from, _) = item else {
                set.items.push(item);
                continue;
            };
            let range =
                self.peek() == Some(b'-') && self.text.get(self.at + 1).is_some_and(|&c| c != b']');
            if !range {
                set.items.push(item);
                continue;
            }
            self.at += 1;
            match self.set_item(&mut set)? {
                Some(Item::Range(to, _)) if to >= from => set.items.push(Item::Range(from, to)),
                Some(Item::Range(..)) => {
                    return self.error("range out of order in character class");
                }
                other => {
                    set.items.push(item);
                    set.items
                        .push(Item::Range(u32::from(b'-'), u32::from(b'-')));
                    set.items.extend(other);
                }
            }
        }
    }

    /// One member of a set; `None` when it went into the set already.
    fn set_item(&mut self, set: &mut Set) -> Parse<Option<Item>> {
        if self.eat(b"[:") {
            let from = self.at;
            if let Some(name) = self.until(b":]") {
                let (name, negated) = match name.strip_prefix(b"^") {
                    Some(n) => (n.to_vec(), true),
                    None => (name, false),
                };
                if name.iter().all(u8::is_ascii_alphabetic) {
                    let Some(items) = posix(&name) else {
                        return self.error("unknown POSIX class name");
                    };
                    if negated {
                        let mut next = 0;
                        for (a, b) in items {
                            if a > next {
                                set.items.push(Item::Range(next, a - 1));
                            }
                            next = b + 1;
                        }
                        set.items.push(Item::Range(next, 0x10_FFFF));
                    } else {
                        set.items
                            .extend(items.into_iter().map(|(a, b)| Item::Range(a, b)));
                    }
                    return Ok(None);
                }
            }
            self.at = from;
            set.items
                .push(Item::Range(u32::from(b':'), u32::from(b':')));
            return Ok(Some(Item::Range(u32::from(b'['), u32::from(b'['))));
        }
        let missing = "missing terminating ] for character class";
        let Some(c) = self.next() else {
            return self.error(missing);
        };
        if c != u32::from(b'\\') {
            return Ok(Some(Item::Range(c, c)));
        }
        let Some(c) = self.next() else {
            return self.error(missing);
        };
        let b = u8::try_from(c).unwrap_or(0);
        if let Some(item) = self.simple_escape(b)? {
            return Ok(Some(item));
        }
        let c = match b {
            b'b' => 8,
            b'1'..=b'7' => {
                self.at -= 1;
                self.octal(3) & 0xFF
            }
            _ => c,
        };
        Ok(Some(Item::Range(c, c)))
    }
}

/// Sorted ASCII ranges of a POSIX class.
fn posix(name: &[u8]) -> Option<Vec<(u32, u32)>> {
    let test: fn(&u8) -> bool = match name {
        b"alpha" => u8::is_ascii_alphabetic,
        b"lower" => u8::is_ascii_lowercase,
        b"upper" => u8::is_ascii_uppercase,
        b"alnum" => u8::is_ascii_alphanumeric,
        b"ascii" => u8::is_ascii,
        b"blank" => |c| matches!(c, b' ' | b'\t'),
        b"cntrl" => u8::is_ascii_control,
        b"digit" => u8::is_ascii_digit,
        b"graph" => u8::is_ascii_graphic,
        b"print" => |c| (32..127).contains(c),
        b"punct" => u8::is_ascii_punctuation,
        b"space" => |c| c.is_ascii_whitespace() || *c == 11,
        b"word" => |c| c.is_ascii_alphanumeric() || *c == b'_',
        b"xdigit" => u8::is_ascii_hexdigit,
        _ => return None,
    };
    let members = (0..=255u8).filter(test).map(u32::from);
    Some(members.map(|c| (c, c)).collect())
}

#[derive(Debug, Clone)]
enum Op {
    Char(u32, bool),
    Any(bool),
    Set(Arc<Set>),
    /// Goes on at the first, and at the second when that fails.
    Split(usize, usize),
    Jump(usize),
    /// Stores the position.
    Save(usize),
    /// Goes back to a stored position.
    Load(usize),
    /// Closes a group: number and where its start is stored.
    Close(usize, usize),
    /// Stores how much there is to go back to.
    Mark(usize),
    /// Forgets the ways back since the mark.
    Cut(usize),
    /// Fails for good since the mark.
    CutFail(usize),
    /// Leaves a loop whose round matched nothing.
    LoopEnd(usize, usize),
    /// Goes back this many characters.
    Behind(usize),
    Place(Place),
    Back(Vec<usize>, bool),
    Call(usize),
    /// The end of a group that may have been called.
    Return(usize),
    IfGroup(Vec<usize>, usize),
    IfRecursion(usize),
    Newline,
    Fail,
    Match,
}

struct Compiler<'n> {
    ops: Vec<Op>,
    names: &'n [(Vec<u8>, usize)],
    groups: usize,
    registers: usize,
}

type Compile<T> = Result<T, &'static str>;

impl Compiler<'_> {
    fn register(&mut self) -> usize {
        self.registers += 1;
        self.registers - 1
    }

    fn put(&mut self, op: Op) -> Compile<usize> {
        if self.ops.len() >= MAX_OPS {
            return Err("regular expression is too large");
        }
        self.ops.push(op);
        Ok(self.ops.len() - 1)
    }

    fn resolve(&self, group: &GroupRef) -> Compile<Vec<usize>> {
        let list: Vec<usize> = match group {
            GroupRef::Number(n) if *n <= self.groups => vec![*n],
            GroupRef::Number(_) => Vec::new(),
            GroupRef::Name(name) => {
                let same = self.names.iter().filter(|n| n.0 == *name);
                same.map(|n| n.1).collect()
            }
        };
        if list.is_empty() {
            return Err("reference to non-existent subpattern");
        }
        Ok(list)
    }

    /// Room for a `Split` whose first way is the next step; `split_end` fills it in.
    fn split(&mut self) -> Compile<usize> {
        self.put(Op::Fail)
    }

    /// The other way of the split goes on here.
    fn split_end(&mut self, at: usize, greedy: bool) {
        let end = self.ops.len();
        self.ops[at] = if greedy {
            Op::Split(at + 1, end)
        } else {
            Op::Split(end, at + 1)
        };
    }

    fn atomic(&mut self, node: &Node) -> Compile<()> {
        let mark = self.register();
        self.put(Op::Mark(mark))?;
        self.node(node)?;
        self.put(Op::Cut(mark))?;
        Ok(())
    }

    fn repeat(&mut self, node: &Node, min: u32, max: Option<u32>, greedy: bool) -> Compile<()> {
        let before = self.ops.len();
        for _ in 0..min {
            self.node(node)?;
            if self.ops.len() == before {
                return Ok(());
            }
        }
        match max {
            Some(max) => {
                let mut ends = Vec::new();
                for _ in min..max {
                    ends.push(self.split()?);
                    self.node(node)?;
                }
                for end in ends {
                    self.split_end(end, greedy);
                }
            }
            None => {
                let start = self.ops.len();
                let from = self.register();
                let end = self.split()?;
                self.put(Op::Save(from))?;
                self.node(node)?;
                let check = self.put(Op::Fail)?;
                self.put(Op::Jump(start))?;
                self.ops[check] = Op::LoopEnd(from, self.ops.len());
                self.split_end(end, greedy);
            }
        }
        Ok(())
    }

    /// An assertion; a way back pushed before it (the "else" of a condition) survives only when
    /// the assertion fails.
    fn look(&mut self, ahead: bool, negated: bool, node: &Node) -> Compile<()> {
        let (mark, from) = (self.register(), self.register());
        self.put(Op::Save(from))?;
        self.put(Op::Mark(mark))?;
        let end = if negated { Some(self.split()?) } else { None };
        if ahead {
            self.node(node)?;
        } else {
            let single = std::slice::from_ref(node);
            let list = if let Node::Alt(l) = node { l } else { single };
            let mut done = Vec::new();
            for (i, one) in list.iter().enumerate() {
                let next = if i + 1 < list.len() {
                    Some(self.split()?)
                } else {
                    None
                };
                let width = width(one).ok_or("lookbehind assertion is not fixed length")?;
                self.put(Op::Behind(width))?;
                self.node(one)?;
                done.push(self.put(Op::Fail)?);
                if let Some(next) = next {
                    self.split_end(next, true);
                }
            }
            for at in done {
                self.ops[at] = Op::Jump(self.ops.len());
            }
        }
        if let Some(end) = end {
            self.put(Op::CutFail(mark))?;
            self.split_end(end, true);
        } else {
            self.put(Op::Cut(mark))?;
            self.put(Op::Load(from))?;
        }
        Ok(())
    }

    fn node(&mut self, node: &Node) -> Compile<()> {
        match node {
            Node::Char(c, caseless) => {
                self.put(Op::Char(if *caseless { fold(*c) } else { *c }, *caseless))?;
            }
            Node::Any(all) => {
                self.put(Op::Any(*all))?;
            }
            Node::Set(s) => {
                self.put(Op::Set(s.clone()))?;
            }
            Node::Cat(list) => {
                for n in list {
                    self.node(n)?;
                }
            }
            Node::Alt(list) => {
                let mut done = Vec::new();
                for (i, one) in list.iter().enumerate() {
                    let next = if i + 1 < list.len() {
                        Some(self.split()?)
                    } else {
                        None
                    };
                    self.node(one)?;
                    done.push(self.put(Op::Fail)?);
                    if let Some(next) = next {
                        self.split_end(next, true);
                    }
                }
                for at in done {
                    self.ops[at] = Op::Jump(self.ops.len());
                }
            }
            Node::Group(n, inner) => {
                let start = self.register();
                self.put(Op::Save(start))?;
                self.node(inner)?;
                self.put(Op::Return(*n))?;
                self.put(Op::Close(*n, start))?;
            }
            Node::Atomic(inner) => self.atomic(inner)?,
            Node::Repeat {
                node,
                min,
                max,
                greedy,
                possessive,
            } => {
                let mark = self.register();
                if *possessive {
                    self.put(Op::Mark(mark))?;
                }
                self.repeat(node, *min, *max, *greedy || *possessive)?;
                if *possessive {
                    self.put(Op::Cut(mark))?;
                }
            }
            Node::Look {
                ahead,
                negated,
                node,
            } => self.look(*ahead, *negated, node)?,
            Node::Cond(condition, yes, no) => {
                let mark = self.register();
                let test = match condition {
                    Condition::Look(_) => {
                        self.put(Op::Mark(mark))?;
                        self.put(Op::Fail)?
                    }
                    _ => self.put(Op::Fail)?,
                };
                if let Condition::Look(look) = condition {
                    self.node(look)?;
                    self.put(Op::Cut(mark))?;
                }
                self.node(yes)?;
                let over = self.put(Op::Fail)?;
                let other = self.ops.len();
                self.ops[test] = match condition {
                    Condition::Group(g) => Op::IfGroup(self.resolve(g)?, other),
                    Condition::Recursion => Op::IfRecursion(other),
                    Condition::Look(_) => Op::Split(test + 1, other),
                    Condition::Never => Op::Jump(other),
                };
                self.node(no)?;
                self.ops[over] = Op::Jump(self.ops.len());
            }
            Node::Place(p) => {
                self.put(Op::Place(*p))?;
            }
            Node::Back(group, caseless) => {
                let groups = self.resolve(group)?;
                self.put(Op::Back(groups, *caseless))?;
            }
            Node::Call(group) => {
                let group = self.resolve(group)?[0];
                self.put(Op::Call(group))?;
            }
            Node::Keep => {
                self.put(Op::Save(0))?;
            }
            Node::Newline => {
                self.put(Op::Newline)?;
            }
        }
        Ok(())
    }
}

/// How many characters a node matches, when that is always the same number.
fn width(node: &Node) -> Option<usize> {
    match node {
        Node::Char(..) | Node::Any(_) | Node::Set(_) => Some(1),
        Node::Cat(list) => list.iter().map(width).sum(),
        Node::Alt(list) => {
            let first = width(list.first()?)?;
            list.iter()
                .all(|n| width(n) == Some(first))
                .then_some(first)
        }
        Node::Group(_, n) | Node::Atomic(n) => width(n),
        Node::Repeat { node, min, max, .. } if *max == Some(*min) => {
            let all = width(node)?.saturating_mul(*min as usize);
            Some(all).filter(|&w| w <= MAX_REPEAT as usize)
        }
        Node::Cond(_, yes, no) => width(yes).filter(|w| width(no) == Some(*w)),
        Node::Look { .. } | Node::Place(_) | Node::Keep => Some(0),
        Node::Repeat { .. } | Node::Back(..) | Node::Call(_) | Node::Newline => None,
    }
}

fn decode(text: &[u8], at: usize, utf8: bool) -> Option<(u32, usize)> {
    let first = *text.get(at)?;
    if !utf8 || first < 0x80 {
        return Some((u32::from(first), 1));
    }
    let n = match first {
        0xF0.. => 4,
        0xE0.. => 3,
        _ => 2,
    };
    let c = text
        .get(at..at + n)
        .and_then(|b| std::str::from_utf8(b).ok());
    match c.and_then(|s| s.chars().next()) {
        Some(c) => Some((u32::from(c), n)),
        None => Some((u32::from(first), 1)),
    }
}

fn digits() -> &'static [(char, char)] {
    static RANGES: OnceLock<Vec<(char, char)>> = OnceLock::new();
    RANGES.get_or_init(|| category_ranges("Nd"))
}

fn single(mut chars: impl Iterator<Item = char>, or: u32) -> u32 {
    match (chars.next(), chars.next()) {
        (Some(c), None) => u32::from(c),
        _ => or,
    }
}

fn fold(c: u32) -> u32 {
    char::from_u32(c).map_or(c, |ch| single(ch.to_lowercase(), c))
}

fn unfold(c: u32) -> u32 {
    char::from_u32(c).map_or(c, |ch| single(ch.to_uppercase(), c))
}

/// Positions of the groups of one match: start and end by group number.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Match {
    groups: Vec<Option<(usize, usize)>>,
}

impl Match {
    fn whole(&self) -> (usize, usize) {
        self.groups[0].unwrap_or((0, 0))
    }
}

#[derive(Debug)]
struct Frame {
    group: usize,
    back_to: usize,
    height: usize,
    depth: usize,
    up: Option<Arc<Frame>>,
}

enum Back {
    Branch(usize, usize, Option<Arc<Frame>>),
    Register(usize, usize),
}

/// One search in one text.
struct Run<'r> {
    regex: &'r Regex,
    text: &'r [u8],
    search_start: usize,
    registers: Vec<usize>,
    stack: Vec<Back>,
    call: Option<Arc<Frame>>,
    steps: u32,
    /// Most steps this search may take.
    limit: u32,
}

#[derive(Debug, Clone)]
struct Regex {
    ops: Vec<Op>,
    /// First step of every group, for calls.
    starts: Vec<usize>,
    registers: usize,
    groups: usize,
    names: Vec<(Vec<u8>, usize)>,
    flags: i32,
}

impl Regex {
    fn new(pattern: &[u8], flags: i32) -> Result<Self, PatternError> {
        let mut parser = Parser {
            text: pattern,
            at: 0,
            flags,
            groups: 0,
            names: Vec::new(),
            depth: 0,
        };
        for (verb, flag) in [(&b"(*UTF8)"[..], flag::UTF8), (b"(*UCP)", flag::UCP)] {
            if parser.eat(verb) {
                parser.flags |= flag;
            }
        }
        let flags = parser.flags;
        if flags & flag::UTF8 != 0 {
            if flags & flag::NEVER_UTF != 0 {
                return parser.error("using UTF is disabled by the application");
            }
            if let Err(e) = std::str::from_utf8(pattern) {
                parser.at = e.valid_up_to();
                return parser.error("invalid UTF-8 string");
            }
        }
        let tree = parser.alternatives()?;
        if parser.at < pattern.len() {
            return parser.error("unmatched parentheses");
        }
        let captures = parser.groups + 1;
        let mut compiler = Compiler {
            ops: Vec::new(),
            names: &parser.names,
            groups: parser.groups,
            registers: captures * 2,
        };
        let done = compiler
            .node(&tree)
            .and_then(|()| compiler.put(Op::Return(0)))
            .and_then(|_| compiler.put(Op::Match));
        if let Err(text) = done {
            return Err(PatternError {
                text,
                offset: pattern.len(),
            });
        }
        let mut starts = vec![0; captures];
        for (i, op) in compiler.ops.iter().enumerate() {
            if let Op::Close(group, register) = op
                && starts[*group] == 0
            {
                let from = |o: &Op| matches!(o, Op::Save(r) if r == register);
                starts[*group] = compiler.ops[..i].iter().position(from).unwrap_or(0);
            }
        }
        Ok(Self {
            starts,
            registers: compiler.registers,
            ops: compiler.ops,
            groups: parser.groups,
            names: parser.names,
            flags,
        })
    }

    fn has(&self, flag: i32) -> bool {
        self.flags & flag != 0
    }

    /// The groups with a name.
    fn named<'a>(&'a self, name: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
        let same = self.names.iter().filter(move |n| n.0 == name);
        same.map(|n| n.1)
    }

    /// The first match at or after `from`. `retry`: only right there, and not an empty one.
    fn search(
        &self,
        text: &[u8],
        from: usize,
        retry: bool,
        left: &mut u64,
    ) -> Result<Option<Match>, i32> {
        let mut run = Run {
            regex: self,
            text,
            search_start: from,
            registers: Vec::new(),
            stack: Vec::new(),
            call: None,
            steps: 0,
            limit: step_limit(*left),
        };
        let mut at = from;
        let found = loop {
            match run.at(at, retry || self.has(flag::NOTEMPTY)) {
                Ok(None) => {}
                done => break done,
            }
            let past_line = self.has(flag::FIRSTLINE) && text.get(at) == Some(&b'\n');
            if retry || self.has(flag::ANCHORED) || past_line {
                break Ok(None);
            }
            match decode(text, at, self.has(flag::UTF8)) {
                Some((_, n)) => at += n,
                None => break Ok(None),
            }
        };
        *left = left.saturating_sub(u64::from(run.steps));
        found
    }

    /// The matches of a text, one after the other; `most`: how many at most.
    fn matches(&self, text: &[u8], most: usize) -> Result<Vec<Match>, i32> {
        let mut unlimited = u64::MAX;
        self.matches_within(text, most, &mut unlimited)
    }

    /// `left`: the steps all the searches may take together.
    fn matches_within(&self, text: &[u8], most: usize, left: &mut u64) -> Result<Vec<Match>, i32> {
        if self.has(flag::UTF8) && std::str::from_utf8(text).is_err() {
            return Err(BAD_UTF8);
        }
        let mut all = Vec::new();
        let (mut at, mut empty) = (0, false);
        while all.len() < most {
            match self.search(text, at, empty, left)? {
                Some(m) => {
                    let (from, to) = m.whole();
                    // With `\K` a match can end where the search began without being empty.
                    if from != to && to <= at {
                        let Some((_, n)) = decode(text, at, self.has(flag::UTF8)) else {
                            break;
                        };
                        at += n;
                        continue;
                    }
                    empty = from == to;
                    at = to;
                    all.push(m);
                }
                None if empty => {
                    let Some((_, n)) = decode(text, at, self.has(flag::UTF8)) else {
                        break;
                    };
                    at += n;
                    empty = false;
                }
                None => break,
            }
        }
        Ok(all)
    }
}

impl Run<'_> {
    fn set(&mut self, register: usize, value: usize) {
        self.stack
            .push(Back::Register(register, self.registers[register]));
        self.registers[register] = value;
    }

    /// Takes back everything down to `height`.
    fn undo(&mut self, height: usize) {
        while self.stack.len() > height {
            if let Some(Back::Register(r, v)) = self.stack.pop() {
                self.registers[r] = v;
            }
        }
    }

    /// Forgets the branches above `height` but not how to restore the registers.
    fn cut(&mut self, height: usize) {
        let mut keep = height;
        for i in height..self.stack.len() {
            if matches!(self.stack[i], Back::Register(..)) {
                self.stack.swap(keep, i);
                keep += 1;
            }
        }
        self.stack.truncate(keep);
    }

    fn next(&self, at: usize) -> Option<(u32, usize)> {
        decode(self.text, at, self.regex.has(flag::UTF8))
    }

    fn before(&self, at: usize) -> Option<(u32, usize)> {
        let mut from = at.checked_sub(1)?;
        if self.regex.has(flag::UTF8) {
            while from > 0 && self.text[from] & 0xC0 == 0x80 {
                from -= 1;
            }
        }
        self.next(from).map(|(c, _)| (c, from))
    }

    /// Length of a newline that starts here.
    fn newline(&self, at: usize) -> Option<usize> {
        let crlf = self.text[at..].starts_with(b"\r\n");
        let c = *self.text.get(at)?;
        match self.regex.flags & flag::NEWLINE_MASK {
            0 | flag::NEWLINE_LF => (c == b'\n').then_some(1),
            flag::NEWLINE_CR => (c == b'\r').then_some(1),
            flag::NEWLINE_CRLF => crlf.then_some(2),
            _ if crlf => Some(2),
            _ => matches!(c, b'\r' | b'\n').then_some(1),
        }
    }

    fn after_newline(&self, at: usize) -> bool {
        (1..=2.min(at)).any(|n| self.newline(at - n) == Some(n))
    }

    fn word(&self, c: Option<(u32, usize)>) -> bool {
        c.is_some_and(|(c, _)| self.in_class(Class::Word, c))
    }

    fn in_class(&self, class: Class, c: u32) -> bool {
        let unicode = self.regex.has(flag::UCP);
        let wide = char::from_u32(c).filter(|_| unicode && c > 127);
        let ascii = u8::try_from(c).ok().filter(u8::is_ascii);
        match class {
            Class::Digit => match wide {
                Some(w) => digits().iter().any(|r| (r.0..=r.1).contains(&w)),
                None => ascii.is_some_and(|b| b.is_ascii_digit()),
            },
            Class::Space => match wide {
                Some(w) => w.is_whitespace(),
                None => ascii.is_some_and(|b| b.is_ascii_whitespace() || b == 11),
            },
            Class::Word => match wide {
                Some(w) => w.is_alphanumeric(),
                None => ascii.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_'),
            },
            Class::HorizontalSpace => {
                matches!(
                    c,
                    9 | 32 | 0xA0 | 0x1680 | 0x180E | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000
                )
            }
            Class::VerticalSpace => matches!(c, 10..=13 | 0x85 | 0x2028 | 0x2029),
        }
    }

    fn in_set(&self, set: &Set, c: u32) -> bool {
        let one = |c: u32| {
            set.items.iter().any(|item| match item {
                Item::Range(a, b) => (*a..=*b).contains(&c),
                Item::Class(class, not) => self.in_class(*class, c) != *not,
                Item::Property(ranges, not) => {
                    let inside = char::from_u32(c)
                        .is_some_and(|c| ranges.iter().any(|r| (r.0..=r.1).contains(&c)));
                    inside != *not
                }
            })
        };
        let found = one(c) || set.caseless && (one(self.fold(c)) || one(self.unfold(c)));
        found != set.negated
    }

    /// Without `PCRE_UTF8` only ASCII letters have two cases.
    fn fold(&self, c: u32) -> u32 {
        if c < 128 || self.regex.has(flag::UTF8) {
            fold(c)
        } else {
            c
        }
    }

    fn unfold(&self, c: u32) -> u32 {
        if c < 128 || self.regex.has(flag::UTF8) {
            unfold(c)
        } else {
            c
        }
    }

    fn place(&self, place: Place, at: usize) -> bool {
        match place {
            Place::TextStart => at == 0,
            Place::LineStart => at == 0 || self.after_newline(at) && at < self.text.len(),
            Place::VeryEnd => at == self.text.len(),
            Place::End => {
                at == self.text.len() || self.newline(at).is_some_and(|n| at + n == self.text.len())
            }
            Place::LineEnd => at == self.text.len() || self.newline(at).is_some(),
            Place::SearchStart => at == self.search_start,
            Place::WordEdge | Place::NoWordEdge => {
                let edge = self.word(self.before(at)) != self.word(self.next(at));
                edge == (place == Place::WordEdge)
            }
        }
    }

    fn group(&self, n: usize) -> Option<(usize, usize)> {
        let (from, to) = (self.registers[n * 2], self.registers[n * 2 + 1]);
        (from != NONE && to != NONE).then_some((from, to))
    }

    /// Matches what a group matched before; the new position.
    fn again(&self, group: (usize, usize), caseless: bool, mut at: usize) -> Option<usize> {
        let mut i = group.0;
        while i < group.1 {
            let ((a, n), (b, m)) = (self.next(i)?, self.next(at)?);
            if a != b && !(caseless && self.fold(a) == self.fold(b)) {
                return None;
            }
            i += n;
            at += m;
        }
        Some(at)
    }

    /// Tries to match at one position.
    fn at(&mut self, start: usize, not_empty: bool) -> Result<Option<Match>, i32> {
        self.registers = vec![NONE; self.regex.registers];
        self.registers[0] = start;
        self.stack.clear();
        self.call = None;
        let regex = self.regex;
        let (mut pc, mut at) = (0, start);
        loop {
            self.steps += 1;
            if self.steps > self.limit || self.stack.len() > MAX_STACK {
                return Err(MATCH_LIMIT);
            }
            let step = |c: bool, n: usize| c.then(|| (pc + 1, at + n));
            let next = match &regex.ops[pc] {
                Op::Char(want, caseless) => self
                    .next(at)
                    .and_then(|(c, n)| step(c == *want || *caseless && self.fold(c) == *want, n)),
                Op::Any(all) => self
                    .next(at)
                    .and_then(|(_, n)| step(*all || self.newline(at).is_none(), n)),
                Op::Set(set) => self
                    .next(at)
                    .and_then(|(c, n)| step(self.in_set(set, c), n)),
                Op::Split(first, second) => {
                    self.stack
                        .push(Back::Branch(*second, at, self.call.clone()));
                    Some((*first, at))
                }
                Op::Jump(to) => Some((*to, at)),
                Op::Save(r) => {
                    self.set(*r, at);
                    Some((pc + 1, at))
                }
                Op::Load(r) => Some((pc + 1, self.registers[*r])),
                Op::Close(group, from) => {
                    let from = self.registers[*from];
                    self.set(group * 2, from);
                    self.set(group * 2 + 1, at);
                    Some((pc + 1, at))
                }
                Op::Mark(r) => {
                    // Its own entry on the stack stays below the mark.
                    let height = self.stack.len() + 1;
                    self.set(*r, height);
                    Some((pc + 1, at))
                }
                Op::Cut(r) => {
                    self.cut(self.registers[*r]);
                    Some((pc + 1, at))
                }
                Op::CutFail(r) => {
                    self.undo(self.registers[*r]);
                    None
                }
                Op::LoopEnd(from, end) => {
                    let to = if self.registers[*from] == at {
                        *end
                    } else {
                        pc + 1
                    };
                    Some((to, at))
                }
                Op::Behind(n) => {
                    let from = (0..*n).try_fold(at, |f, _| self.before(f).map(|b| b.1));
                    from.map(|f| (pc + 1, f))
                }
                Op::Place(place) => step(self.place(*place, at), 0),
                Op::Back(groups, caseless) => groups
                    .iter()
                    .find_map(|&g| self.group(g))
                    .and_then(|g| self.again(g, *caseless, at))
                    .map(|to| (pc + 1, to)),
                Op::Call(group) => {
                    let depth = self.call.as_ref().map_or(0, |f| f.depth) + 1;
                    if depth > MAX_CALLS {
                        return Err(RECURSION_LIMIT);
                    }
                    self.call = Some(Arc::new(Frame {
                        group: *group,
                        back_to: pc + 1,
                        height: self.stack.len(),
                        depth,
                        up: self.call.take(),
                    }));
                    Some((regex.starts[*group], at))
                }
                Op::Return(group) => match self.call.clone().filter(|f| f.group == *group) {
                    Some(frame) => {
                        // A call is atomic and leaves the groups as they were.
                        self.undo(frame.height);
                        self.call = frame.up.clone();
                        Some((frame.back_to, at))
                    }
                    None => Some((pc + 1, at)),
                },
                Op::IfGroup(groups, other) => {
                    let set = groups.iter().any(|&g| self.group(g).is_some());
                    Some((if set { pc + 1 } else { *other }, at))
                }
                Op::IfRecursion(other) => {
                    Some((if self.call.is_some() { pc + 1 } else { *other }, at))
                }
                Op::Newline => {
                    let crlf = self.text[at..].starts_with(b"\r\n");
                    match self.next(at) {
                        _ if crlf => Some((pc + 1, at + 2)),
                        Some((10..=13 | 0x85 | 0x2028 | 0x2029, n)) => Some((pc + 1, at + n)),
                        _ => None,
                    }
                }
                Op::Fail => None,
                Op::Match if not_empty && at == start => None,
                Op::Match => {
                    self.registers[1] = at;
                    let mut groups: Vec<_> = (0..=regex.groups).map(|g| self.group(g)).collect();
                    // `\K` may have moved the start behind the end.
                    let from = self.registers[0];
                    groups[0] = Some((from.min(at), at));
                    while groups.last() == Some(&None) {
                        groups.pop();
                    }
                    return Ok(Some(Match { groups }));
                }
            };
            (pc, at) = match next {
                Some(n) => n,
                None => loop {
                    match self.stack.pop() {
                        Some(Back::Register(r, v)) => self.registers[r] = v,
                        Some(Back::Branch(pc, at, call)) => {
                            self.call = call;
                            break (pc, at);
                        }
                        None => return Ok(None),
                    }
                },
            };
        }
    }
}

/// `REGEX_FORMAT_*` of `regex.inc`.
const FORMAT_NOCOPY: i32 = 1;
const FORMAT_FIRSTONLY: i32 = 2;

/// Where a match and its groups are in a text, in bytes; a group that took no part is `None`.
pub type Places = Vec<Option<(usize, usize)>>;

/// A compiled pattern for the other plugin languages: the engine of the `regex` natives over
/// UTF-8 text.
#[derive(Debug, Clone)]
pub struct Pattern(Regex);

impl Pattern {
    pub fn new(
        pattern: &str,
        ignore_case: bool,
        multiline: bool,
        dotall: bool,
        verbose: bool,
    ) -> Result<Self, String> {
        let mut flags = flag::UTF8 | flag::UCP;
        for (on, flag) in [
            (ignore_case, flag::CASELESS),
            (multiline, flag::MULTILINE),
            (dotall, flag::DOTALL),
            (verbose, flag::EXTENDED),
        ] {
            if on {
                flags |= flag;
            }
        }
        Regex::new(pattern.as_bytes(), flags)
            .map(Self)
            .map_err(|e| format!("{} at position {}", e.text, e.offset))
    }

    /// How many steps the compiled pattern has: what compiling it cost.
    pub fn steps(&self) -> usize {
        self.0.ops.len()
    }

    /// About how many bytes the compiled pattern takes.
    pub fn bytes(&self) -> usize {
        self.0.ops.len() * size_of::<Op>() + self.0.starts.len() * size_of::<usize>()
    }

    /// How many groups a match has beside itself.
    pub fn groups(&self) -> usize {
        self.0.groups
    }

    pub fn names(&self) -> Vec<(String, usize)> {
        let names = self.0.names.iter();
        names
            .map(|(name, at)| (String::from_utf8_lossy(name).into_owned(), *at))
            .collect()
    }

    /// At most `most` matches, one after the other.
    /// `steps`: how long it may still search; what it used is taken off.
    pub fn matches(&self, text: &str, most: usize, steps: &mut u64) -> Result<Vec<Places>, String> {
        let all = self.0.matches_within(text.as_bytes(), most, steps);
        Ok(all
            .map_err(gave_up)?
            .into_iter()
            .map(|m| m.groups)
            .collect())
    }

    /// A match that starts where the text starts; an empty one counts.
    pub fn at_start(&self, text: &str, steps: &mut u64) -> Result<Option<Places>, String> {
        let mut run = Run {
            regex: &self.0,
            text: text.as_bytes(),
            search_start: 0,
            registers: Vec::new(),
            stack: Vec::new(),
            call: None,
            steps: 0,
            limit: step_limit(*steps),
        };
        let found = run.at(0, false);
        *steps = steps.saturating_sub(u64::from(run.steps));
        Ok(found.map_err(gave_up)?.map(|m| m.groups))
    }
}

fn step_limit(left: u64) -> u32 {
    u32::try_from(left).unwrap_or(MAX_STEPS).min(MAX_STEPS)
}

fn gave_up(code: i32) -> String {
    format!("the search gave up (error {code})")
}

/// What a `Regex:` handle stands for: the expression and the parts of its last match.
#[derive(Debug)]
pub(crate) struct Expression {
    regex: Regex,
    text: Vec<u8>,
    parts: Vec<(usize, usize)>,
}

impl Expression {
    /// Keeps the parts of up to `most` matches; their number, 0 without a match.
    fn run(&mut self, text: Vec<u8>, most: usize) -> Result<i32, i32> {
        let all = self.regex.matches(&text, most)?;
        let parts = all.iter().flat_map(|m| m.groups.iter());
        self.parts = parts.map(|g| g.unwrap_or((0, 0))).collect();
        self.text = text;
        Ok(self.parts.len() as i32)
    }
}

pub(crate) const fn store() -> Handles<Expression> {
    Handles::new("regex")
}

impl Regex {
    /// The replacement of one match, with `$1`, `${name}`, `$&` and so on filled in.
    fn expand(&self, format: &[u8], text: &[u8], m: &Match, out: &mut Vec<u8>) {
        let (from, to) = m.whole();
        let group = |n: usize| {
            let (a, b) = m.groups.get(n).copied().flatten().unwrap_or((0, 0));
            &text[a..b]
        };
        let mut i = 0;
        while let Some(&c) = format.get(i) {
            i += 1;
            if c != b'$' && c != b'\\' {
                out.push(c);
                continue;
            }
            let rest = &format[i..];
            let digits = rest
                .iter()
                .take(2)
                .take_while(|c| c.is_ascii_digit())
                .count();
            let number = (1..=digits).rev().find_map(|n| {
                let v = rest[..n]
                    .iter()
                    .fold(0, |v, d| v * 10 + usize::from(d - b'0'));
                (v <= self.groups).then_some((v, n))
            });
            if let Some((n, len)) = number {
                out.extend(group(n));
                i += len;
                continue;
            }
            match rest.first() {
                Some(&next) if next == c => out.push(c),
                Some(b'&') => out.extend(group(0)),
                Some(b'`') => out.extend(&text[..from]),
                Some(b'\'') => out.extend(&text[to..]),
                Some(b'_') => out.extend(text),
                Some(b'+') => out.extend(group(m.groups.len() - 1)),
                Some(b'{') => {
                    let name = rest
                        .iter()
                        .position(|&c| c == b'}')
                        .map(|end| &rest[1..end]);
                    let number = name
                        .and_then(|n| std::str::from_utf8(n).ok()?.parse().ok())
                        .filter(|&n: &usize| n <= self.groups);
                    let same: Vec<usize> = match (number, name) {
                        (Some(n), _) => vec![n],
                        (None, Some(name)) => self.named(name).collect(),
                        (None, None) => Vec::new(),
                    };
                    let set = same
                        .iter()
                        .find(|&&n| m.groups.get(n).is_some_and(Option::is_some));
                    match (name, set.or(same.first())) {
                        (Some(name), Some(&n)) => {
                            out.extend(group(n));
                            i += name.len() + 1;
                        }
                        _ => {
                            out.push(c);
                            continue;
                        }
                    }
                }
                _ => {
                    out.push(c);
                    continue;
                }
            }
            i += 1;
        }
    }

    /// The text with its matches replaced, and how many there were.
    fn replace(&self, text: &[u8], format: &[u8], flags: i32) -> Result<(Vec<u8>, usize), i32> {
        let most = if flags & FORMAT_FIRSTONLY != 0 {
            1
        } else {
            usize::MAX
        };
        let all = self.matches(text, most)?;
        let copy = flags & FORMAT_NOCOPY == 0;
        let (mut out, mut at) = (Vec::new(), 0);
        for m in &all {
            let (from, to) = m.whole();
            if copy {
                out.extend(&text[at..from.max(at)]);
            }
            self.expand(format, text, m, &mut out);
            at = to;
        }
        if copy {
            out.extend(&text[at..]);
        }
        Ok((out, all.len()))
    }
}

type Res = Result<i32, AmxError>;

/// The `i`, `m`, `s` and `x` of the older natives.
fn letters(vm: &PawnVm, p: i32, index: usize) -> Res {
    if vm.param_or(p, index, 0)? == 0 {
        return Ok(0);
    }
    let one = |c: &u8| match c {
        b'i' => flag::CASELESS,
        b'm' => flag::MULTILINE,
        b's' => flag::DOTALL,
        b'x' => flag::EXTENDED,
        _ => 0,
    };
    Ok(vm
        .param_bytes(p, index)?
        .iter()
        .map(one)
        .fold(0, |a, b| a | b))
}

/// Compiles argument `at`; a broken pattern leaves its message (arguments `error`, `error + 1`)
/// and its place (argument `code`).
fn compile(
    vm: &mut PawnVm,
    p: i32,
    at: usize,
    flags: i32,
    error: usize,
    code: usize,
) -> Result<Option<Expression>, AmxError> {
    match Regex::new(&vm.param_bytes(p, at)?, flags) {
        Ok(regex) => Ok(Some(Expression {
            regex,
            text: Vec::new(),
            parts: Vec::new(),
        })),
        Err(e) => {
            let (addr, max) = (vm.param(p, error)?, vm.param(p, error + 1)?.max(0) as usize);
            if max > 0 {
                vm.set_bytes(addr, e.text.as_bytes(), max)?;
            }
            vm.write_cell(vm.param(p, code)?, e.offset as i32)?;
            Ok(None)
        }
    }
}

/// Matches with an expression of its own and gives the handle for `regex_substr`.
fn match_once(
    s: &mut AmxxHostState,
    vm: &mut PawnVm,
    p: i32,
    made: Option<Expression>,
    most: usize,
    code: usize,
) -> Res {
    let Some(mut e) = made else {
        return Ok(-1);
    };
    let text = vm.param_bytes(p, 1)?;
    let out = vm.param(p, code)?;
    match e.run(text, most) {
        Err(error) => {
            vm.write_cell(out, error)?;
            Ok(-2)
        }
        Ok(n) => {
            vm.write_cell(out, n)?;
            Ok(if n > 0 { s.regexes.add(e) } else { 0 })
        }
    }
}

fn match_compiled(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, most: usize) -> Res {
    let text = vm.param_bytes(p, 1)?;
    let result = s.regexes.get(vm.param(p, 2)?)?.run(text, most);
    vm.write_cell(vm.param(p, 3)?, result.unwrap_or_else(|e| e))?;
    Ok(result.unwrap_or(-2))
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("regex_compile", |s, vm, p| {
        let flags = letters(vm, p, 5)?;
        let made = compile(vm, p, 1, flags, 3, 2)?;
        Ok(made.map_or(-1, |e| s.regexes.add(e)))
    }),
    ("regex_compile_ex", |s, vm, p| {
        let flags = vm.param(p, 2)?;
        let made = compile(vm, p, 1, flags, 3, 5)?;
        Ok(made.map_or(-1, |e| s.regexes.add(e)))
    }),
    ("regex_match", |s, vm, p| {
        let flags = letters(vm, p, 6)?;
        let made = compile(vm, p, 2, flags, 4, 3)?;
        match_once(s, vm, p, made, 1, 3)
    }),
    ("regex_match_all", |s, vm, p| {
        let flags = vm.param(p, 3)?;
        let made = compile(vm, p, 2, flags, 4, 6)?;
        match_once(s, vm, p, made, usize::MAX, 6)
    }),
    ("regex_match_c", |s, vm, p| match_compiled(s, vm, p, 1)),
    ("regex_match_all_c", |s, vm, p| {
        match_compiled(s, vm, p, usize::MAX)
    }),
    ("regex_substr", |s, vm, p| {
        let part = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        let (out, max) = (vm.param(p, 3)?, vm.param(p, 4)?.max(0) as usize);
        let e = s.regexes.get(vm.param(p, 1)?)?;
        let Some(&(from, to)) = e.parts.get(part) else {
            return Ok(0);
        };
        vm.set_bytes(out, &e.text[from..to], max)?;
        Ok(1)
    }),
    ("regex_replace", |s, vm, p| {
        let (addr, max) = (vm.param(p, 2)?, vm.param(p, 3)?);
        let (text, format) = (vm.param_bytes(p, 2)?, vm.param_bytes(p, 4)?);
        let flags = vm.param_or(p, 5, 0)?;
        let e = s.regexes.get(vm.param(p, 1)?)?;
        if max <= 0 {
            return Ok(0);
        }
        match e.regex.replace(&text, &format, flags) {
            Ok((_, 0)) => Ok(0),
            Ok((new, n)) => {
                vm.set_bytes(addr, &new, max as usize)?;
                Ok(n as i32)
            }
            Err(code) => {
                vm.write_cell(vm.param(p, 6)?, code)?;
                Ok(-2)
            }
        }
    }),
    ("regex_free", |s, vm, p| s.regexes.destroy(vm, p)),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pattern: &str, text: &str) -> Option<Vec<String>> {
        let regex = Regex::new(pattern.as_bytes(), 0).expect(pattern);
        let all = regex.matches(text.as_bytes(), 1).expect("no limit");
        let part = |g: &Option<(usize, usize)>| g.map_or(String::new(), |(a, b)| text[a..b].into());
        all.first().map(|m| m.groups.iter().map(part).collect())
    }

    #[test]
    fn matches_and_groups() {
        for (pattern, text, want) in [
            ("a(b|c)+d", "xabcbd", Some(&["abcbd", "b"][..])),
            ("(a*)*b", "aab", Some(&["aab", ""])),
            ("(a*?)b", "aab", Some(&["aab", "aa"])),
            ("(?<=ab|c)d", "abd", Some(&["d"])),
            ("(?<!a)b", "ab", None),
            ("(?>a+)ab", "aaab", None),
            ("a++b", "aab", Some(&["aab"])),
            ("(?i)HeL(?-i)lo", "xhello", Some(&["hello"])),
            ("(\\w+) \\1", "a the the", Some(&["the the", "the"])),
            ("\\((?:[^()]|(?R))*\\)", "f(a(b)c)d", Some(&["(a(b)c)"])),
            ("^(a)?(?(1)b|c)$", "ab", Some(&["ab", "a"])),
            ("^(a)?(?(1)b|c)$", "c", Some(&["c"])),
            ("^(?(?=a)ab|cd)", "cd", Some(&["cd"])),
            ("a{2,3}?", "aaaa", Some(&["aa"])),
            ("a{,3}", "a{,3}", Some(&["a{,3}"])),
            ("[]a-c-]+", "-]b", Some(&["-]b"])),
            ("[[:digit:][:^alpha:]]+", "a1.", Some(&["1."])),
            ("foo\\Kbar", "foobar", Some(&["bar"])),
            ("\\Qa.b\\E+", "a.bb", Some(&["a.bb"])),
            ("(?|(a)|(b))\\1", "bb", Some(&["bb", "b"])),
            ("x$", "x\n", Some(&["x"])),
        ] {
            let got = find(pattern, text);
            let got = got
                .as_ref()
                .map(|g| g.iter().map(String::as_str).collect::<Vec<_>>());
            assert_eq!(got.as_deref(), want, "{pattern} in {text}");
        }
    }

    #[test]
    fn a_kept_start_inside_a_look_does_not_loop() {
        for (pattern, text, count) in [("(?<=\\Ka)", "aab", 2), ("(?=a\\K)", "aa", 2)] {
            let regex = Regex::new(pattern.as_bytes(), 0).expect(pattern);
            let all = regex.matches(text.as_bytes(), 100).expect("no limit");
            assert!(all.len() <= count, "{pattern}: {}", all.len());
        }
    }

    #[test]
    fn broken_patterns_are_refused() {
        for bad in [
            "(",
            ")",
            "[a",
            "*a",
            "a{2,1}",
            "(?<n>a)(?<n>b)",
            "\\2(a)",
            "(?<=a+)b",
            "(?z)",
        ] {
            assert!(Regex::new(bad.as_bytes(), 0).is_err(), "{bad}");
        }
        assert!(Regex::new("(".repeat(5000).as_bytes(), 0).is_err());
        assert!(Regex::new(b"((a{999}){999}){999}", 0).is_err());
    }

    #[test]
    fn endless_searches_end() {
        let regex = Regex::new(b"(a+)+$", 0).unwrap();
        let text = [&[b'a'; 40][..], b"b"].concat();
        assert_eq!(regex.matches(&text, 1), Err(MATCH_LIMIT));
        let regex = Regex::new(b"(?R)", 0).unwrap();
        assert_eq!(regex.matches(b"a", 1), Err(RECURSION_LIMIT));
        let regex = Regex::new(b"(a|b)*c", 0).unwrap();
        assert_eq!(regex.matches(&[b'a'; 1000], 1), Ok(Vec::new()));
        assert!(Regex::new(b"(?:){65535}{65535}{65535}", 0).is_ok());
    }
}
