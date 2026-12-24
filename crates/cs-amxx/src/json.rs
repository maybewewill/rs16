//! `json.inc`: JSON values by handle, with the limits and the output of the parson library.

use std::collections::BTreeMap;

use crate::containers::Handles;
use crate::natives::AmxxHostState;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

const INVALID: i32 = -1;
const MAX_NESTING: usize = 512;

#[derive(Debug, Clone, Default)]
enum Value {
    #[default]
    Null,
    Str(Vec<u8>),
    Num(f64),
    Bool(bool),
    Array(Vec<u32>),
    Object(Vec<(Vec<u8>, u32)>),
}

impl Value {
    /// `JSONType` of `json.inc`.
    fn kind(&self) -> i32 {
        match self {
            Self::Null => 1,
            Self::Str(_) => 2,
            Self::Num(_) => 3,
            Self::Object(_) => 4,
            Self::Array(_) => 5,
            Self::Bool(_) => 6,
        }
    }

    fn children(&self) -> Vec<u32> {
        match self {
            Self::Array(v) => v.clone(),
            Self::Object(v) => v.iter().map(|e| e.1).collect(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
struct Node {
    parent: Option<u32>,
    value: Value,
}

/// All values, by a number that is never used twice, so that a handle into a freed tree is
/// noticed.
#[derive(Debug, Default)]
struct Tree {
    nodes: BTreeMap<u32, Node>,
    next: u32,
}

impl Tree {
    fn add(&mut self, value: Value) -> u32 {
        self.next += 1;
        for child in value.children() {
            if let Some(n) = self.nodes.get_mut(&child) {
                n.parent = Some(self.next);
            }
        }
        self.nodes.insert(
            self.next,
            Node {
                parent: None,
                value,
            },
        );
        self.next
    }

    fn value(&self, id: u32) -> &Value {
        self.nodes.get(&id).map_or(&Value::Null, |n| &n.value)
    }

    fn remove(&mut self, id: u32) {
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            if let Some(n) = self.nodes.remove(&id) {
                todo.extend(n.value.children());
            }
        }
    }

    fn copy(&mut self, id: u32) -> u32 {
        let value = match self.value(id).clone() {
            Value::Array(v) => Value::Array(v.into_iter().map(|c| self.copy(c)).collect()),
            Value::Object(v) => {
                let entries = v.into_iter().map(|(k, c)| (k, self.copy(c)));
                Value::Object(entries.collect())
            }
            other => other,
        };
        self.add(value)
    }

    fn root(&self, mut id: u32) -> u32 {
        while let Some(up) = self.nodes.get(&id).and_then(|n| n.parent) {
            id = up;
        }
        id
    }

    /// How many values `id` lies in, itself included.
    fn depth(&self, mut id: u32) -> usize {
        let mut n = 1;
        while let Some(up) = self.nodes.get(&id).and_then(|n| n.parent) {
            id = up;
            n += 1;
        }
        n
    }

    /// How many levels hang below `id`, itself included.
    fn height(&self, id: u32) -> usize {
        let mut most = 0;
        let mut todo = vec![(id, 1)];
        while let Some((id, level)) = todo.pop() {
            most = most.max(level);
            todo.extend(
                self.value(id)
                    .children()
                    .into_iter()
                    .map(|c| (c, level + 1)),
            );
        }
        most
    }

    /// Hangs `child` below `parent`; fails when it belongs somewhere already.
    fn adopt(&mut self, parent: u32, child: u32) -> bool {
        if self.root(parent) == child || self.depth(parent) + self.height(child) > MAX_NESTING {
            return false;
        }
        match self.nodes.get_mut(&child) {
            Some(n) if n.parent.is_none() => {
                n.parent = Some(parent);
                true
            }
            _ => false,
        }
    }

    fn entries(&self, id: u32) -> &[(Vec<u8>, u32)] {
        match self.value(id) {
            Value::Object(v) => v,
            _ => &[],
        }
    }

    fn key(&self, id: u32, name: &[u8]) -> Option<u32> {
        self.entries(id).iter().find(|e| e.0 == name).map(|e| e.1)
    }

    /// The value of a name, with `dots` as the path `a.b.c`.
    fn find(&self, id: u32, name: &[u8], dots: bool) -> Option<u32> {
        if !dots {
            return self.key(id, name);
        }
        name.split(|&b| b == b'.')
            .try_fold(id, |id, part| self.key(id, part))
    }

    fn set(&mut self, id: u32, name: &[u8], child: u32, dots: bool) -> bool {
        if dots && name.iter().filter(|&&b| b == b'.').count() >= MAX_NESTING {
            return false;
        }
        if dots && let Some(at) = name.iter().position(|&b| b == b'.') {
            let (first, rest) = (&name[..at], &name[at + 1..]);
            if let Some(sub) = self.key(id, first) {
                return matches!(self.value(sub), Value::Object(_))
                    && self.set(sub, rest, child, true);
            }
            let sub = self.add(Value::Object(Vec::new()));
            return self.set(sub, rest, child, true) && self.set(id, first, sub, false);
        }
        if !self.adopt(id, child) {
            return false;
        }
        let Some(Node {
            value: Value::Object(list),
            ..
        }) = self.nodes.get_mut(&id)
        else {
            return false;
        };
        match list.iter_mut().find(|e| e.0 == name) {
            Some(entry) => {
                let old = std::mem::replace(&mut entry.1, child);
                self.remove(old);
            }
            None => list.push((name.to_vec(), child)),
        }
        true
    }

    fn unset(&mut self, id: u32, name: &[u8], dots: bool) -> bool {
        let (id, name) = match name.iter().rposition(|&b| b == b'.') {
            Some(at) if dots => match self.find(id, &name[..at], true) {
                Some(sub) => (sub, &name[at + 1..]),
                None => return false,
            },
            _ => (id, name),
        };
        let Some(at) = self.entries(id).iter().position(|e| e.0 == name) else {
            return false;
        };
        if let Some(Node {
            value: Value::Object(list),
            ..
        }) = self.nodes.get_mut(&id)
        {
            let old = list.swap_remove(at).1;
            self.remove(old);
        }
        true
    }

    fn equal(&self, a: u32, b: u32) -> bool {
        match (self.value(a), self.value(b)) {
            (Value::Null, Value::Null) => true,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => (a - b).abs() < 0.000_001,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| self.equal(a, b))
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len()
                    && x.iter()
                        .all(|(k, v)| self.key(b, k).is_some_and(|o| self.equal(*v, o)))
            }
            _ => false,
        }
    }

    fn fits(&self, schema: u32, id: u32) -> bool {
        match (self.value(schema), self.value(id)) {
            (Value::Null, _) => true,
            (Value::Array(s), Value::Array(v)) => s
                .first()
                .is_none_or(|&s| v.iter().all(|&v| self.fits(s, v))),
            (Value::Object(s), Value::Object(_)) => s
                .iter()
                .all(|(k, s)| self.key(id, k).is_some_and(|v| self.fits(*s, v))),
            (a, b) => a.kind() == b.kind(),
        }
    }

    fn write(&self, id: u32, level: Option<usize>, out: &mut Vec<u8>) {
        let value = self.value(id);
        let children = match value {
            Value::Null => return out.extend(b"null"),
            Value::Bool(b) => return out.extend(if *b { &b"true"[..] } else { b"false" }),
            Value::Num(n) => return out.extend(number(*n).bytes()),
            Value::Str(s) => return write_string(s, out),
            Value::Array(_) | Value::Object(_) => value.children(),
        };
        let line = |out: &mut Vec<u8>, level: usize| {
            out.push(b'\n');
            out.resize(out.len() + level * 4, b' ');
        };
        let object = matches!(value, Value::Object(_));
        out.push(if object { b'{' } else { b'[' });
        for (i, &child) in children.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            if let Some(l) = level {
                line(out, l + 1);
            }
            if object {
                write_string(&self.entries(id)[i].0, out);
                out.extend(if level.is_some() { &b": "[..] } else { b":" });
            }
            self.write(child, level.map(|l| l + 1), out);
        }
        if let Some(l) = level.filter(|_| !children.is_empty()) {
            line(out, l);
        }
        out.push(if object { b'}' } else { b']' });
    }

    fn text(&self, id: u32, pretty: bool) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(id, pretty.then_some(0), &mut out);
        out
    }
}

/// `%1.17g`.
fn number(n: f64) -> String {
    if !n.is_finite() {
        return "null".to_string();
    }
    let e = format!("{n:.16e}");
    let (digits, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| match s.contains('.') {
        true => s.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => s.to_string(),
    };
    if (-4..17).contains(&exp) {
        trim(&format!("{n:.*}", (16 - exp) as usize))
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(digits), exp.abs())
    }
}

fn write_string(s: &[u8], out: &mut Vec<u8>) {
    out.push(b'"');
    for &b in s {
        match b {
            b'"' => out.extend(b"\\\""),
            b'\\' => out.extend(b"\\\\"),
            b'/' => out.extend(b"\\/"),
            8 => out.extend(b"\\b"),
            12 => out.extend(b"\\f"),
            b'\n' => out.extend(b"\\n"),
            b'\r' => out.extend(b"\\r"),
            b'\t' => out.extend(b"\\t"),
            0..32 => out.extend(format!("\\u{b:04x}").bytes()),
            _ => out.push(b),
        }
    }
    out.push(b'"');
}

struct Parser<'t> {
    text: &'t [u8],
    at: usize,
    tree: &'t mut Tree,
}

impl Parser<'_> {
    fn blanks(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, what: &[u8]) -> Option<()> {
        self.text
            .get(self.at..)?
            .starts_with(what)
            .then(|| self.at += what.len())
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        self.at += 4;
        digits
            .iter()
            .try_fold(0, |v, &d| Some(v * 16 + char::from(d).to_digit(16)?))
    }

    fn string(&mut self) -> Option<Vec<u8>> {
        self.eat(b"\"")?;
        let mut out = Vec::new();
        loop {
            let b = *self.text.get(self.at)?;
            self.at += 1;
            match b {
                b'"' => return Some(out),
                0..32 => return None,
                b'\\' => {
                    let c = *self.text.get(self.at)?;
                    self.at += 1;
                    out.push(match c {
                        b'"' | b'\\' | b'/' => c,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'u' => {
                            let mut code = self.hex()?;
                            if (0xD800..0xDC00).contains(&code) {
                                self.eat(b"\\u")?;
                                let low = self.hex()?.checked_sub(0xDC00).filter(|&l| l < 0x400)?;
                                code = 0x1_0000 + ((code - 0xD800) << 10) + low;
                            }
                            let c = char::from_u32(code)?;
                            out.extend(c.encode_utf8(&mut [0; 4]).bytes());
                            continue;
                        }
                        _ => return None,
                    });
                }
                _ => out.push(b),
            }
        }
    }

    fn number(&mut self) -> Option<f64> {
        let rest = &self.text[self.at..];
        let n = rest
            .iter()
            .take_while(|b| b.is_ascii_digit() || b"+-.eE".contains(b))
            .count();
        let s = std::str::from_utf8(&rest[..n]).ok()?;
        let digits = s.strip_prefix('-').unwrap_or(s).as_bytes();
        let leading_zero =
            digits.first() == Some(&b'0') && digits.get(1).is_some_and(u8::is_ascii_digit);
        if leading_zero || !digits.first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        self.at += n;
        s.parse().ok()
    }

    fn value(&mut self, depth: usize) -> Option<u32> {
        if depth > MAX_NESTING {
            return None;
        }
        self.blanks();
        let value = match *self.text.get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut list: Vec<(Vec<u8>, u32)> = Vec::new();
                self.blanks();
                while self.eat(b"}").is_none() {
                    if !list.is_empty() {
                        self.eat(b",")?;
                        self.blanks();
                    }
                    let key = self.string()?;
                    if list.iter().any(|e| e.0 == key) {
                        return None;
                    }
                    self.blanks();
                    self.eat(b":")?;
                    list.push((key, self.value(depth + 1)?));
                    self.blanks();
                }
                Value::Object(list)
            }
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                self.blanks();
                while self.eat(b"]").is_none() {
                    if !list.is_empty() {
                        self.eat(b",")?;
                    }
                    list.push(self.value(depth + 1)?);
                    self.blanks();
                }
                Value::Array(list)
            }
            b'"' => Value::Str(self.string()?),
            b't' => {
                self.eat(b"true")?;
                Value::Bool(true)
            }
            b'f' => {
                self.eat(b"false")?;
                Value::Bool(false)
            }
            b'n' => {
                self.eat(b"null")?;
                Value::Null
            }
            _ => Value::Num(self.number()?),
        };
        Some(self.tree.add(value))
    }
}

/// Blanks out `//` and `/* */` outside of strings.
fn without_comments(text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    let (mut i, mut quoted) = (0, false);
    while i < out.len() {
        match out[i] {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'/' if !quoted => {
                let end = match out.get(i + 1) {
                    Some(b'/') => out[i..].iter().position(|&b| b == b'\n'),
                    Some(b'*') => out[i + 2..]
                        .windows(2)
                        .position(|w| w == b"*/")
                        .map(|n| n + 4),
                    _ => Some(0),
                };
                let end = end.map_or(out.len(), |n| i + n);
                out[i..end].fill(b' ');
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn parse(tree: &mut Tree, text: &[u8]) -> Option<u32> {
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    // Parsed apart, so that nothing of a broken text stays behind.
    let mut fresh = Tree {
        next: tree.next,
        ..Tree::default()
    };
    let mut parser = Parser {
        text,
        at: 0,
        tree: &mut fresh,
    };
    let id = parser.value(0)?;
    tree.next = fresh.next;
    tree.nodes.append(&mut fresh.nodes);
    Some(id)
}

#[derive(Debug)]
pub(crate) struct JsonStore {
    tree: Tree,
    handles: Handles<u32>,
}

impl Default for JsonStore {
    fn default() -> Self {
        Self {
            tree: Tree::default(),
            handles: Handles::new("JSON"),
        }
    }
}

impl JsonStore {
    fn id(&mut self, vm: &PawnVm, p: i32, index: usize) -> Result<u32, AmxError> {
        let handle = vm.param(p, index)?;
        match self.handles.get(handle) {
            Ok(id) if self.tree.nodes.contains_key(id) => Ok(*id),
            _ => Err(AmxError::Native(format!("Invalid JSON value! {handle}"))),
        }
    }

    fn array(&mut self, vm: &PawnVm, p: i32) -> Result<(u32, Vec<u32>), AmxError> {
        let id = self.id(vm, p, 1)?;
        match self.tree.value(id) {
            Value::Array(v) => Ok((id, v.clone())),
            _ => Err(AmxError::Native(format!(
                "Invalid JSON array! {}",
                vm.param(p, 1)?
            ))),
        }
    }

    fn object(&mut self, vm: &PawnVm, p: i32) -> Result<u32, AmxError> {
        let id = self.id(vm, p, 1)?;
        match self.tree.value(id) {
            Value::Object(_) => Ok(id),
            _ => Err(AmxError::Native(format!(
                "Invalid JSON object! {}",
                vm.param(p, 1)?
            ))),
        }
    }

    fn handle(&mut self, id: Option<u32>) -> i32 {
        id.map_or(INVALID, |id| self.handles.add(id))
    }

    /// The array element the arguments name.
    fn element(&mut self, vm: &PawnVm, p: i32) -> Result<Option<u32>, AmxError> {
        let (_, list) = self.array(vm, p)?;
        let i = usize::try_from(vm.param(p, 2)?).ok();
        Ok(i.and_then(|i| list.get(i).copied()))
    }

    /// The object member the arguments name; `dots` is the index of the dot notation flag.
    fn member(&mut self, vm: &PawnVm, p: i32, dots: usize) -> Result<Option<u32>, AmxError> {
        let id = self.object(vm, p)?;
        let dots = vm.param_or(p, dots, 0)? != 0;
        Ok(self.tree.find(id, &vm.param_bytes(p, 2)?, dots))
    }

    fn number(&self, id: Option<u32>) -> i32 {
        match id.map(|id| self.tree.value(id)) {
            Some(Value::Num(n)) => *n as i32,
            _ => 0,
        }
    }

    fn real(&self, id: Option<u32>) -> i32 {
        match id.map(|id| self.tree.value(id)) {
            Some(Value::Num(n)) => (*n as f32).to_bits() as i32,
            _ => 0,
        }
    }

    fn boolean(&self, id: Option<u32>) -> i32 {
        i32::from(id.is_some_and(|id| matches!(self.tree.value(id), Value::Bool(true))))
    }

    fn string(&self, id: Option<u32>, vm: &mut PawnVm, p: i32, out: usize) -> Res {
        let text = match id.map(|id| self.tree.value(id)) {
            Some(Value::Str(s)) => &s[..],
            _ => b"",
        };
        let (addr, max) = (vm.param(p, out)?, vm.param(p, out + 1)?.max(0) as usize);
        Ok(vm.set_bytes(addr, text, max)? as i32)
    }

    fn replace(&mut self, vm: &PawnVm, p: i32, new: u32) -> Res {
        let (id, list) = self.array(vm, p)?;
        let i = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        if i >= list.len() || !self.tree.adopt(id, new) {
            return Ok(0);
        }
        self.tree.remove(list[i]);
        if let Some(Node {
            value: Value::Array(v),
            ..
        }) = self.tree.nodes.get_mut(&id)
        {
            v[i] = new;
        }
        Ok(1)
    }

    fn append(&mut self, vm: &PawnVm, p: i32, new: u32) -> Res {
        let (id, _) = self.array(vm, p)?;
        if !self.tree.adopt(id, new) {
            return Ok(0);
        }
        if let Some(Node {
            value: Value::Array(v),
            ..
        }) = self.tree.nodes.get_mut(&id)
        {
            v.push(new);
        }
        Ok(1)
    }

    fn set(&mut self, vm: &PawnVm, p: i32, new: u32, dots: usize) -> Res {
        let id = self.object(vm, p)?;
        let dots = vm.param_or(p, dots, 0)? != 0;
        Ok(i32::from(self.tree.set(
            id,
            &vm.param_bytes(p, 2)?,
            new,
            dots,
        )))
    }
}

/// Reads a new value from an argument.
type Make = fn(&PawnVm, i32, usize) -> Result<Value, AmxError>;

const STRING: Make = |vm, p, i| Ok(Value::Str(vm.param_bytes(p, i)?));
const NUMBER: Make = |vm, p, i| Ok(Value::Num(f64::from(vm.param(p, i)?)));
const REAL: Make = |vm, p, i| Ok(Value::Num(f64::from(vm.param_f32(p, i)?)));
const BOOL: Make = |vm, p, i| Ok(Value::Bool(vm.param(p, i)? != 0));
const NULL: Make = |_, _, _| Ok(Value::Null);
const OBJECT: Make = |_, _, _| Ok(Value::Object(Vec::new()));
const ARRAY: Make = |_, _, _| Ok(Value::Array(Vec::new()));

fn init(s: &mut AmxxHostState, vm: &PawnVm, p: i32, make: Make) -> Res {
    let id = s.json.tree.add(make(vm, p, 1)?);
    Ok(s.json.handle(Some(id)))
}

/// Runs `put` with a new value and drops the value again when it found no place.
fn place(s: &mut AmxxHostState, value: Value, put: impl FnOnce(&mut JsonStore, u32) -> Res) -> Res {
    let id = s.json.tree.add(value);
    let result = put(&mut s.json, id);
    if result != Ok(1) {
        s.json.tree.remove(id);
    }
    result
}

fn replace(s: &mut AmxxHostState, vm: &PawnVm, p: i32, make: Make) -> Res {
    let value = make(vm, p, 3)?;
    place(s, value, |j, id| j.replace(vm, p, id))
}

fn append(s: &mut AmxxHostState, vm: &PawnVm, p: i32, make: Make) -> Res {
    let value = make(vm, p, 2)?;
    place(s, value, |j, id| j.append(vm, p, id))
}

fn set(s: &mut AmxxHostState, vm: &PawnVm, p: i32, make: Make, dots: usize) -> Res {
    let value = make(vm, p, 3)?;
    place(s, value, |j, id| j.set(vm, p, id, dots))
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("json_parse", |s, vm, p| {
        let mut text = vm.param_bytes(p, 1)?;
        if vm.param_or(p, 2, 0)? != 0 {
            let Some(file) = s.fs().read(&String::from_utf8_lossy(&text)) else {
                return Ok(INVALID);
            };
            text = file;
        }
        if vm.param_or(p, 3, 0)? != 0 {
            text = without_comments(&text);
        }
        let id = parse(&mut s.json.tree, &text);
        Ok(s.json.handle(id))
    }),
    ("json_equals", |s, vm, p| {
        let (a, b) = (s.json.id(vm, p, 1)?, s.json.id(vm, p, 2)?);
        Ok(i32::from(s.json.tree.equal(a, b)))
    }),
    ("json_validate", |s, vm, p| {
        let (a, b) = (s.json.id(vm, p, 1)?, s.json.id(vm, p, 2)?);
        Ok(i32::from(s.json.tree.fits(a, b)))
    }),
    ("json_get_parent", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        let parent = s.json.tree.nodes.get(&id).and_then(|n| n.parent);
        Ok(s.json.handle(parent))
    }),
    ("json_get_type", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        Ok(s.json.tree.value(id).kind())
    }),
    ("json_init_object", |s, vm, p| init(s, vm, p, OBJECT)),
    ("json_init_array", |s, vm, p| init(s, vm, p, ARRAY)),
    ("json_init_string", |s, vm, p| init(s, vm, p, STRING)),
    ("json_init_number", |s, vm, p| init(s, vm, p, NUMBER)),
    ("json_init_real", |s, vm, p| init(s, vm, p, REAL)),
    ("json_init_bool", |s, vm, p| init(s, vm, p, BOOL)),
    ("json_init_null", |s, vm, p| init(s, vm, p, NULL)),
    ("json_deep_copy", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        let copy = s.json.tree.copy(id);
        Ok(s.json.handle(Some(copy)))
    }),
    ("json_free", |s, vm, p| {
        let addr = vm.param(p, 1)?;
        let handle = vm.read_cell(addr)?;
        let Some(id) = s.json.handles.remove(handle) else {
            return Err(AmxError::Native(format!("Invalid JSON value! {handle}")));
        };
        // A value inside another one belongs to that one.
        if s.json
            .tree
            .nodes
            .get(&id)
            .is_some_and(|n| n.parent.is_none())
        {
            s.json.tree.remove(id);
        }
        vm.write_cell(addr, INVALID)?;
        Ok(1)
    }),
    ("json_get_string", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        s.json.string(Some(id), vm, p, 2)
    }),
    ("json_get_number", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        Ok(s.json.number(Some(id)))
    }),
    ("json_get_real", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        Ok(s.json.real(Some(id)))
    }),
    ("json_get_bool", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        Ok(s.json.boolean(Some(id)))
    }),
    // Arrays.
    ("json_array_get_value", |s, vm, p| {
        let id = s.json.element(vm, p)?;
        Ok(s.json.handle(id))
    }),
    ("json_array_get_string", |s, vm, p| {
        let id = s.json.element(vm, p)?;
        s.json.string(id, vm, p, 3)
    }),
    ("json_array_get_number", |s, vm, p| {
        let id = s.json.element(vm, p)?;
        Ok(s.json.number(id))
    }),
    ("json_array_get_real", |s, vm, p| {
        let id = s.json.element(vm, p)?;
        Ok(s.json.real(id))
    }),
    ("json_array_get_bool", |s, vm, p| {
        let id = s.json.element(vm, p)?;
        Ok(s.json.boolean(id))
    }),
    ("json_array_get_count", |s, vm, p| {
        Ok(s.json.array(vm, p)?.1.len() as i32)
    }),
    ("json_array_replace_value", |s, vm, p| {
        let id = s.json.id(vm, p, 3)?;
        s.json.replace(vm, p, id)
    }),
    ("json_array_replace_string", |s, vm, p| {
        replace(s, vm, p, STRING)
    }),
    ("json_array_replace_number", |s, vm, p| {
        replace(s, vm, p, NUMBER)
    }),
    ("json_array_replace_real", |s, vm, p| {
        replace(s, vm, p, REAL)
    }),
    ("json_array_replace_bool", |s, vm, p| {
        replace(s, vm, p, BOOL)
    }),
    ("json_array_replace_null", |s, vm, p| {
        replace(s, vm, p, NULL)
    }),
    ("json_array_append_value", |s, vm, p| {
        let id = s.json.id(vm, p, 2)?;
        s.json.append(vm, p, id)
    }),
    ("json_array_append_string", |s, vm, p| {
        append(s, vm, p, STRING)
    }),
    ("json_array_append_number", |s, vm, p| {
        append(s, vm, p, NUMBER)
    }),
    ("json_array_append_real", |s, vm, p| append(s, vm, p, REAL)),
    ("json_array_append_bool", |s, vm, p| append(s, vm, p, BOOL)),
    ("json_array_append_null", |s, vm, p| append(s, vm, p, NULL)),
    ("json_array_remove", |s, vm, p| {
        let (id, mut list) = s.json.array(vm, p)?;
        let i = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        if i >= list.len() {
            return Ok(0);
        }
        s.json.tree.remove(list.remove(i));
        if let Some(n) = s.json.tree.nodes.get_mut(&id) {
            n.value = Value::Array(list);
        }
        Ok(1)
    }),
    ("json_array_clear", |s, vm, p| {
        let (id, list) = s.json.array(vm, p)?;
        list.into_iter().for_each(|c| s.json.tree.remove(c));
        if let Some(n) = s.json.tree.nodes.get_mut(&id) {
            n.value = Value::Array(Vec::new());
        }
        Ok(1)
    }),
    // Objects.
    ("json_object_get_value", |s, vm, p| {
        let id = s.json.member(vm, p, 3)?;
        Ok(s.json.handle(id))
    }),
    ("json_object_get_string", |s, vm, p| {
        let id = s.json.member(vm, p, 5)?;
        s.json.string(id, vm, p, 3)
    }),
    ("json_object_get_number", |s, vm, p| {
        let id = s.json.member(vm, p, 3)?;
        Ok(s.json.number(id))
    }),
    ("json_object_get_real", |s, vm, p| {
        let id = s.json.member(vm, p, 3)?;
        Ok(s.json.real(id))
    }),
    ("json_object_get_bool", |s, vm, p| {
        let id = s.json.member(vm, p, 3)?;
        Ok(s.json.boolean(id))
    }),
    ("json_object_get_count", |s, vm, p| {
        let id = s.json.object(vm, p)?;
        Ok(s.json.tree.entries(id).len() as i32)
    }),
    ("json_object_get_name", |s, vm, p| {
        let id = s.json.object(vm, p)?;
        let i = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        let name = s.json.tree.entries(id).get(i).map_or(&b""[..], |e| &e.0);
        let (out, max) = (vm.param(p, 3)?, vm.param(p, 4)?.max(0) as usize);
        Ok(vm.set_bytes(out, name, max)? as i32)
    }),
    ("json_object_get_value_at", |s, vm, p| {
        let id = s.json.object(vm, p)?;
        let i = usize::try_from(vm.param(p, 2)?).unwrap_or(usize::MAX);
        let value = s.json.tree.entries(id).get(i).map(|e| e.1);
        Ok(s.json.handle(value))
    }),
    ("json_object_has_value", |s, vm, p| {
        let kind = vm.param_or(p, 3, -1)?;
        let found = s.json.member(vm, p, 4)?;
        let fits = |id| kind == -1 || s.json.tree.value(id).kind() == kind;
        Ok(i32::from(found.is_some_and(fits)))
    }),
    ("json_object_set_value", |s, vm, p| {
        let id = s.json.id(vm, p, 3)?;
        s.json.set(vm, p, id, 4)
    }),
    ("json_object_set_string", |s, vm, p| {
        set(s, vm, p, STRING, 4)
    }),
    ("json_object_set_number", |s, vm, p| {
        set(s, vm, p, NUMBER, 4)
    }),
    ("json_object_set_real", |s, vm, p| set(s, vm, p, REAL, 4)),
    ("json_object_set_bool", |s, vm, p| set(s, vm, p, BOOL, 4)),
    ("json_object_set_null", |s, vm, p| set(s, vm, p, NULL, 3)),
    ("json_object_remove", |s, vm, p| {
        let id = s.json.object(vm, p)?;
        let dots = vm.param_or(p, 3, 0)? != 0;
        Ok(i32::from(s.json.tree.unset(
            id,
            &vm.param_bytes(p, 2)?,
            dots,
        )))
    }),
    ("json_object_clear", |s, vm, p| {
        let id = s.json.object(vm, p)?;
        let old = s.json.tree.value(id).children();
        old.into_iter().for_each(|c| s.json.tree.remove(c));
        if let Some(n) = s.json.tree.nodes.get_mut(&id) {
            n.value = Value::Object(Vec::new());
        }
        Ok(1)
    }),
    // Text.
    ("json_serial_size", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        let text = s.json.tree.text(id, vm.param_or(p, 2, 0)? != 0);
        Ok(text.len() as i32 + i32::from(vm.param_or(p, 3, 0)? != 0))
    }),
    ("json_serial_to_string", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        let text = s.json.tree.text(id, vm.param_or(p, 4, 0)? != 0);
        let (out, max) = (vm.param(p, 2)?, vm.param(p, 3)?.max(0) as usize);
        Ok(vm.set_bytes(out, &text, max)? as i32)
    }),
    ("json_serial_to_file", |s, vm, p| {
        let id = s.json.id(vm, p, 1)?;
        let text = s.json.tree.text(id, vm.param_or(p, 3, 0)? != 0);
        let path = s.fs().write_path(&vm.param_string(p, 2)?);
        Ok(i32::from(
            path.is_some_and(|p| std::fs::write(p, text).is_ok()),
        ))
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn round(text: &str) -> Option<String> {
        let mut tree = Tree::default();
        let id = parse(&mut tree, text.as_bytes())?;
        String::from_utf8(tree.text(id, false)).ok()
    }

    #[test]
    fn texts_go_both_ways() {
        let text = r#"[{"a":1,"b.c":[true,null,-2.5,1e+30]},"\u00e9\n\/"]"#;
        assert_eq!(
            round(text).unwrap(),
            "[{\"a\":1,\"b.c\":[true,null,-2.5,1e+30]},\"\u{e9}\\n\\/\"]"
        );
        for bad in [
            "",
            "[1,]",
            "{\"a\":1,\"a\":2}",
            "01",
            "\"\\ud800\"",
            "[1 2]",
            "{a:1}",
        ] {
            assert_eq!(round(bad), None, "{bad}");
        }
        let deep = "[".repeat(100_000);
        assert_eq!(round(&deep), None);
    }

    #[test]
    fn values_cannot_be_nested_without_end() {
        let mut tree = Tree::default();
        let root = tree.add(Value::Object(Vec::new()));
        let leaf = tree.add(Value::Null);
        let name = vec!["a"; 100_000].join(".");
        assert!(!tree.set(root, name.as_bytes(), leaf, true));
        let mut top = leaf;
        let mut levels = 1;
        loop {
            let above = tree.add(Value::Object(Vec::new()));
            if !tree.set(above, b"a", top, false) {
                break;
            }
            (top, levels) = (above, levels + 1);
        }
        assert_eq!(levels, MAX_NESTING);
    }

    #[test]
    fn numbers_look_like_printf() {
        for (n, text) in [
            (45.0, "45"),
            (0.1, "0.10000000000000001"),
            (f64::from(-5.31f32), "-5.309999942779541"),
            (1e-7, "9.9999999999999995e-08"),
        ] {
            assert_eq!(number(n), text);
        }
    }

    #[test]
    fn dotted_names_and_ownership() {
        let mut t = Tree::default();
        let root = t.add(Value::Object(Vec::new()));
        let v = t.add(Value::Bool(true));
        assert!(t.set(root, b"a.b", v, true));
        assert_eq!(t.find(root, b"a.b", true), Some(v));
        assert_eq!(t.find(root, b"a.b", false), None);
        assert!(!t.set(root, b"c", v, false), "a value has one parent");
        assert!(!t.set(root, b"c", root, false), "no loops");
        assert!(t.unset(root, b"a.b", true));
        assert_eq!(t.text(root, true), b"{\n    \"a\": {}\n}");
        t.remove(root);
        assert!(t.nodes.is_empty());
    }
}
