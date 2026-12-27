//! The module `json`, and JSON for what the game keeps.

use std::collections::HashMap;

use crate::bigint::BigInt;
use crate::builtins::{ANY, Args, NAMES, Native, func};
use crate::error::PyError;
use crate::value::{Heap, HeapObj, Inner, ObjId, ObjKey, PyInstance, PyKey, PyVal, Same};
use crate::vm::{Host, MAX_SEQ_LEN, MAX_STR_LEN, PyVm, Res};

/// Lists and dicts may be so deep in each other.
const MAX_DEPTH: usize = 200;

/// How `json.dumps` writes.
#[derive(Debug, Clone)]
struct Style {
    /// What each level is moved to the right with; `None` writes one line.
    indent: Option<String>,
    comma: String,
    colon: String,
    sort_keys: bool,
    skip_keys: bool,
    ascii: bool,
    allow_nan: bool,
}

/// Why there is no JSON of a value: the kind of the exception, and its text.
type Wrong = (&'static str, String);

struct Writer<'a> {
    heap: &'a Heap,
    style: &'a Style,
    out: String,
    /// The lists and dicts around the value.
    around: Vec<ObjId>,
    /// So many of them are objects with a value of `default` in their place: no level to the eye.
    unseen: usize,
    /// What the function `default` gave for an object.
    instead: &'a HashMap<ObjId, PyVal>,
    /// The objects that it has to be asked for.
    unknown: Vec<ObjId>,
    asks: bool,
    items: u64,
}

/// Serializes a [`PyVal`] into a JSON string for what the game keeps or sends.
pub fn json_dumps(
    heap: &Heap,
    val: &PyVal,
    indent: Option<usize>,
    sort_keys: bool,
) -> Result<String, String> {
    let style = Style {
        comma: if indent.is_some() { "," } else { ", " }.to_string(),
        indent: indent.map(|n| " ".repeat(n)),
        colon: ": ".to_string(),
        sort_keys,
        skip_keys: false,
        ascii: false,
        allow_nan: false,
    };
    let none = HashMap::new();
    let mut writer = Writer::new(heap, &style, &none, false);
    writer.value(val).map_err(|(kind, why)| match kind {
        "MemoryError" => format!("MemoryError: {why}"),
        _ => why,
    })?;
    Ok(writer.out)
}

impl<'a> Writer<'a> {
    fn new(
        heap: &'a Heap,
        style: &'a Style,
        instead: &'a HashMap<ObjId, PyVal>,
        asks: bool,
    ) -> Self {
        Self {
            heap,
            style,
            out: String::new(),
            around: Vec::new(),
            unseen: 0,
            instead,
            unknown: Vec::new(),
            asks,
            items: 0,
        }
    }

    fn push(&mut self, text: &str) -> Result<(), Wrong> {
        if self.out.len().saturating_add(text.len()) > MAX_STR_LEN {
            let why = format!("the JSON is longer than the most, {MAX_STR_LEN} bytes");
            return Err(("MemoryError", why));
        }
        self.out.push_str(text);
        Ok(())
    }

    fn line(&mut self) -> Result<(), Wrong> {
        if let Some(indent) = &self.style.indent {
            self.push("\n")?;
            for _ in self.unseen..self.around.len() {
                self.push(indent)?;
            }
        }
        Ok(())
    }

    fn float(&self, x: f64) -> Result<String, Wrong> {
        if x.is_finite() {
            return Ok(crate::format::float_repr(x));
        }
        let shown = crate::format::float_repr(x);
        if !self.style.allow_nan {
            let why = format!("Out of range float values are not JSON compliant: {shown}");
            return Err(("ValueError", why));
        }
        Ok(match (x.is_nan(), x > 0.0) {
            (true, _) => "NaN",
            (false, true) => "Infinity",
            (false, false) => "-Infinity",
        }
        .to_string())
    }

    fn value(&mut self, value: &PyVal) -> Result<(), Wrong> {
        self.items += 1;
        match value {
            PyVal::None => self.push("null"),
            PyVal::Bool(b) => self.push(if *b { "true" } else { "false" }),
            PyVal::Int(n) => self.push(&n.to_string()),
            PyVal::Float(x) => {
                let text = self.float(*x)?;
                self.push(&text)
            }
            PyVal::Str(text) => self.text(text),
            PyVal::Tuple(items) => self.row(ObjId(usize::MAX), items),
            PyVal::Handle(id) => self.object(*id),
        }
    }

    fn object(&mut self, id: ObjId) -> Result<(), Wrong> {
        let heap = self.heap;
        match heap.get(id) {
            Some(HeapObj::List(items)) => self.row(id, items),
            Some(HeapObj::Dict(entries)) => self.dict(id, entries),
            Some(HeapObj::BigInt(n)) => self.push(&n.to_string()),
            Some(HeapObj::Instance(PyInstance {
                inner: Inner::Value(inner),
                ..
            })) if !matches!(
                heap.of(inner),
                Some(
                    HeapObj::Set(_)
                        | HeapObj::FrozenSet(_)
                        | HeapObj::Bytes(_)
                        | HeapObj::Deque { .. }
                )
            ) =>
            {
                self.value(inner)
            }
            _ => match self.instead.get(&id) {
                Some(value) => {
                    self.enter(id)?;
                    // Not one level deeper to the eye.
                    self.unseen += 1;
                    self.value(value)?;
                    self.unseen -= 1;
                    self.around.pop();
                    Ok(())
                }
                None if self.asks => {
                    self.unknown.push(id);
                    self.push("0")
                }
                None => Err(("TypeError", String::new())),
            },
        }
    }

    fn enter(&mut self, id: ObjId) -> Result<(), Wrong> {
        if id.0 != usize::MAX && self.around.contains(&id) {
            return Err(("ValueError", "Circular reference detected".to_string()));
        }
        if self.around.len() >= MAX_DEPTH {
            let why = format!("the values are nested too deeply for JSON, more than {MAX_DEPTH}");
            return Err(("ValueError", why));
        }
        self.around.push(id);
        Ok(())
    }

    fn row(&mut self, id: ObjId, items: &[PyVal]) -> Result<(), Wrong> {
        if items.is_empty() {
            return self.push("[]");
        }
        self.enter(id)?;
        self.push("[")?;
        for (at, item) in items.iter().enumerate() {
            if at > 0 {
                self.push(&self.style.comma)?;
            }
            self.line()?;
            self.value(item)?;
        }
        self.around.pop();
        self.line()?;
        self.push("]")
    }

    fn key(&self, key: &PyKey) -> Result<Option<String>, Wrong> {
        Ok(Some(match key {
            PyKey::Str(text) => text.clone(),
            PyKey::Int(n) => n.to_string(),
            PyKey::Whole(n) => self.float(*n as f64)?,
            PyKey::FloatBits(bits) => self.float(f64::from_bits(*bits))?,
            PyKey::Bool(b) => b.to_string(),
            PyKey::None => "null".to_string(),
            PyKey::Object(ObjKey {
                same: Same::Big(n), ..
            }) => n.to_string(),
            PyKey::Object(ObjKey {
                same: Same::Value(inner),
                ..
            }) => return self.key(inner),
            _ if self.style.skip_keys => return Ok(None),
            PyKey::Tuple(_) => {
                let why = "keys must be str, int, float, bool or None, not tuple".to_string();
                return Err(("TypeError", why));
            }
            PyKey::Object(_) => return Err(("TypeError", "keys".to_string())),
        }))
    }

    fn dict(&mut self, id: ObjId, entries: &[(PyKey, PyVal)]) -> Result<(), Wrong> {
        if entries.is_empty() {
            return self.push("{}");
        }
        let mut pairs: Vec<(&PyKey, &PyVal)> = entries.iter().map(|(k, v)| (k, v)).collect();
        if self.style.sort_keys {
            self.sort(&mut pairs)?;
        }
        self.enter(id)?;
        self.push("{")?;
        let mut first = true;
        for (key, value) in pairs {
            let Some(name) = self.key(key)? else { continue };
            if !first {
                self.push(&self.style.comma)?;
            }
            first = false;
            self.line()?;
            self.text(&name)?;
            self.push(&self.style.colon)?;
            self.value(value)?;
        }
        self.around.pop();
        self.line()?;
        self.push("}")
    }

    fn sort(&self, pairs: &mut [(&PyKey, &PyVal)]) -> Result<(), Wrong> {
        fn number(key: &PyKey) -> Option<f64> {
            match key {
                PyKey::Int(n) | PyKey::Whole(n) => Some(*n as f64),
                PyKey::Bool(b) => Some(f64::from(u8::from(*b))),
                PyKey::FloatBits(bits) => Some(f64::from_bits(*bits)),
                _ => None,
            }
        }
        fn name(key: &PyKey) -> &'static str {
            match key {
                PyKey::Str(_) => "str",
                PyKey::Int(_) => "int",
                PyKey::Whole(_) | PyKey::FloatBits(_) => "float",
                PyKey::Bool(_) => "bool",
                PyKey::None => "NoneType",
                PyKey::Tuple(_) => "tuple",
                PyKey::Object(_) => "object",
            }
        }
        if pairs.iter().all(|(k, _)| matches!(k, PyKey::Str(_))) {
            pairs.sort_by(|(a, _), (b, _)| match (a, b) {
                (PyKey::Str(a), PyKey::Str(b)) => a.cmp(b),
                _ => std::cmp::Ordering::Equal,
            });
            return Ok(());
        }
        if pairs.iter().all(|(k, _)| number(k).is_some()) {
            pairs.sort_by(|(a, _), (b, _)| match (a, b) {
                (PyKey::Int(a), PyKey::Int(b)) => a.cmp(b),
                _ => number(a)
                    .partial_cmp(&number(b))
                    .unwrap_or(std::cmp::Ordering::Equal),
            });
            return Ok(());
        }
        if pairs.len() < 2 {
            return Ok(());
        }
        let fits = |a: &PyKey, b: &PyKey| match (a, b) {
            (PyKey::Str(_), PyKey::Str(_)) => true,
            _ => number(a).is_some() && number(b).is_some(),
        };
        let wrong = pairs.windows(2).find(|two| !fits(two[1].0, two[0].0));
        let (a, b) = wrong.map_or(("NoneType", "NoneType"), |two| {
            (name(two[1].0), name(two[0].0))
        });
        let why = format!("'<' not supported between instances of '{a}' and '{b}'");
        Err(("TypeError", why))
    }

    fn text(&mut self, text: &str) -> Result<(), Wrong> {
        self.push("\"")?;
        let mut from = 0;
        for (at, c) in text.char_indices() {
            let plain = match c {
                '"' | '\\' => false,
                ' '..='~' => true,
                c if (c as u32) < 0x20 => false,
                _ => !self.style.ascii,
            };
            if plain {
                continue;
            }
            self.push(&text[from..at])?;
            from = at + c.len_utf8();
            match c {
                '"' => self.push("\\\"")?,
                '\\' => self.push("\\\\")?,
                '\n' => self.push("\\n")?,
                '\r' => self.push("\\r")?,
                '\t' => self.push("\\t")?,
                '\x08' => self.push("\\b")?,
                '\x0c' => self.push("\\f")?,
                c => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        self.push(&format!("\\u{unit:04x}"))?;
                    }
                }
            }
        }
        self.push(&text[from..])?;
        self.push("\"")
    }
}

/// `json.loads`
struct Reader {
    text: String,
    at: usize,
    object_hook: Option<PyVal>,
    pairs_hook: Option<PyVal>,
    parse_float: Option<PyVal>,
    parse_int: Option<PyVal>,
}

impl Reader {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn wrong<T>(&self, vm: &mut PyVm, why: &str, at: usize) -> Res<T> {
        let before = &self.text[..at.min(self.text.len())];
        let line = before.matches('\n').count() + 1;
        let start = before.rfind('\n').map_or(0, |n| n + 1);
        let column = before[start..].chars().count() + 1;
        let place = before.chars().count();
        let text = format!("{why}: line {line} column {column} (char {place})");
        let error = vm.err_with("JSONDecodeError", vec![PyVal::Str(text)]);
        if let PyError::Runtime { value, .. } = &error
            && let Some(PyVal::Handle(exc)) = value.0.clone()
        {
            let parts = [
                ("msg", PyVal::text(why)),
                ("doc", PyVal::text(&*self.text)),
                ("pos", PyVal::Int(place as i64)),
                ("lineno", PyVal::Int(line as i64)),
                ("colno", PyVal::Int(column as i64)),
            ];
            for (name, value) in parts {
                vm.set_own_attr(exc, name, value, None)?;
            }
        }
        Err(error)
    }

    fn value(&mut self, vm: &mut PyVm, depth: usize, host: Host) -> Res {
        vm.consume_fuel(1)?;
        let start = self.at;
        match self.peek() {
            Some(b'"') => {
                let text = self.string(vm)?;
                vm.new_text(text)
            }
            Some(b'[') => self.row(vm, depth + 1, host),
            Some(b'{') => self.object(vm, depth + 1, host),
            Some(b'-' | b'0'..=b'9') => self.number(vm, host),
            _ => {
                let words = [
                    ("null", PyVal::None),
                    ("true", PyVal::Bool(true)),
                    ("false", PyVal::Bool(false)),
                    ("NaN", PyVal::Float(f64::NAN)),
                    ("Infinity", PyVal::Float(f64::INFINITY)),
                ];
                for (word, value) in words {
                    if self.text[start..].starts_with(word) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                self.wrong(vm, "Expecting value", start)
            }
        }
    }

    fn string(&mut self, vm: &mut PyVm) -> Res<String> {
        let start = self.at;
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let Some(len) = rest.find(|c: char| c == '"' || c == '\\' || (c as u32) < 0x20) else {
                return self.wrong(vm, "Unterminated string starting at", start);
            };
            out.push_str(&rest[..len]);
            self.at += len;
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {}
                _ => return self.wrong(vm, "Invalid control character at", self.at),
            }
            let escape = self.at;
            self.at += 1;
            let c = match self.peek() {
                Some(c @ (b'"' | b'\\' | b'/')) => char::from(c),
                Some(b'b') => '\x08',
                Some(b'f') => '\x0c',
                Some(b'n') => '\n',
                Some(b'r') => '\r',
                Some(b't') => '\t',
                Some(b'u') => {
                    let Some(mut code) = self.hex(self.at + 1) else {
                        return self.wrong(vm, "Invalid \\uXXXX escape", self.at);
                    };
                    self.at += 4;
                    if (0xd800..0xdc00).contains(&code)
                        && self.text[self.at + 1..].starts_with("\\u")
                        && let Some(low @ 0xdc00..0xe000) = self.hex(self.at + 3)
                    {
                        code = 0x10000 + (code - 0xd800) * 0x400 + low - 0xdc00;
                        self.at += 6;
                    }
                    match char::from_u32(code) {
                        Some(c) => c,
                        None => {
                            let why = "Half of a surrogate pair is no letter here";
                            return self.wrong(vm, why, escape);
                        }
                    }
                }
                None => return self.wrong(vm, "Unterminated string starting at", start),
                _ => return self.wrong(vm, "Invalid \\escape", escape),
            };
            self.at += 1;
            out.push(c);
        }
    }

    fn hex(&self, at: usize) -> Option<u32> {
        let digits = self.text.get(at..at + 4)?;
        let all = digits.bytes().all(|b| b.is_ascii_hexdigit());
        all.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self, vm: &mut PyVm, host: Host) -> Res {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
            if self.text[self.at..].starts_with("Infinity") {
                self.at += "Infinity".len();
                return Ok(PyVal::Float(f64::NEG_INFINITY));
            }
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            _ if self.digits() == 0 => return self.wrong(vm, "Expecting value", start),
            _ => {}
        }
        let mut whole = true;
        let end = self.at;
        if self.peek() == Some(b'.') {
            self.at += 1;
            match self.digits() {
                0 => self.at = end,
                _ => whole = false,
            }
        }
        let end = self.at;
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            match self.digits() {
                0 => self.at = end,
                _ => whole = false,
            }
        }
        let text = self.text[start..self.at].to_string();
        let hook = if whole {
            &self.parse_int
        } else {
            &self.parse_float
        };
        if let Some(hook) = hook.clone() {
            return vm.call1(&hook, PyVal::Str(text), host);
        }
        if !whole {
            return Ok(PyVal::Float(text.parse().unwrap_or(f64::NAN)));
        }
        if let Ok(n) = text.parse() {
            return Ok(PyVal::Int(n));
        }
        if text.len() > 4300 {
            return Err(vm.too_many_digits());
        }
        let n = BigInt::parse(text.trim_start_matches('-'), 10).unwrap_or_default();
        vm.new_int(if text.starts_with('-') { n.neg() } else { n })
    }

    fn deep(&self, vm: &PyVm, depth: usize, what: &str) -> Res<()> {
        match depth > MAX_DEPTH {
            true => {
                let why = format!(
                    "maximum recursion depth exceeded while decoding a JSON {what} from a unicode string"
                );
                Err(vm.runtime_err("RecursionError", why))
            }
            false => Ok(()),
        }
    }

    fn row(&mut self, vm: &mut PyVm, depth: usize, mut host: Host) -> Res {
        self.deep(vm, depth, "array")?;
        self.at += 1;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return vm.new_list(items);
        }
        loop {
            if items.len() >= MAX_SEQ_LEN {
                return Err(vm.runtime_err("MemoryError", "a list in the JSON is too long"));
            }
            items.push(self.value(vm, depth, host.as_deref_mut())?);
            self.space();
            match self.peek() {
                Some(b']') => {
                    self.at += 1;
                    return vm.new_list(items);
                }
                Some(b',') => {}
                _ => return self.wrong(vm, "Expecting ',' delimiter", self.at),
            }
            let comma = self.at;
            self.at += 1;
            self.space();
            if self.peek() == Some(b']') {
                return self.wrong(vm, "Illegal trailing comma before end of array", comma);
            }
        }
    }

    fn object(&mut self, vm: &mut PyVm, depth: usize, mut host: Host) -> Res {
        self.deep(vm, depth, "object")?;
        self.at += 1;
        let mut pairs: Vec<(String, PyVal)> = Vec::new();
        self.space();
        let mut more = self.peek() != Some(b'}');
        while more {
            if self.peek() != Some(b'"') {
                let why = "Expecting property name enclosed in double quotes";
                return self.wrong(vm, why, self.at);
            }
            if pairs.len() >= MAX_SEQ_LEN {
                return Err(vm.runtime_err("MemoryError", "a dict in the JSON is too long"));
            }
            let key = self.string(vm)?;
            self.space();
            if self.peek() != Some(b':') {
                return self.wrong(vm, "Expecting ':' delimiter", self.at);
            }
            self.at += 1;
            self.space();
            pairs.push((key, self.value(vm, depth, host.as_deref_mut())?));
            self.space();
            match self.peek() {
                Some(b'}') => more = false,
                Some(b',') => {
                    let comma = self.at;
                    self.at += 1;
                    self.space();
                    if self.peek() == Some(b'}') {
                        return self.wrong(
                            vm,
                            "Illegal trailing comma before end of object",
                            comma,
                        );
                    }
                }
                _ => return self.wrong(vm, "Expecting ',' delimiter", self.at),
            }
        }
        self.at += 1;
        if let Some(hook) = self.pairs_hook.clone() {
            let pair = |(k, v): (String, PyVal)| PyVal::tuple(vec![PyVal::Str(k), v]);
            let pairs = vm.new_list(pairs.into_iter().map(pair).collect())?;
            return vm.call1(&hook, pairs, host);
        }
        let mut entries: Vec<(PyKey, PyVal)> = Vec::with_capacity(pairs.len());
        let mut places: HashMap<String, usize> = HashMap::with_capacity(pairs.len());
        for (key, value) in pairs {
            match places.get(&key) {
                Some(at) => entries[*at].1 = value,
                None => {
                    places.insert(key.clone(), entries.len());
                    entries.push((PyKey::Str(key), value));
                }
            }
        }
        let dict = vm.new_dict(entries)?;
        match self.object_hook.clone() {
            Some(hook) => vm.call1(&hook, dict, host),
            None => Ok(dict),
        }
    }
}

impl PyVm {
    fn dumps(&mut self, args: &Args, mut host: Host) -> Res {
        const NAMES: [&str; 9] = [
            "skipkeys",
            "ensure_ascii",
            "check_circular",
            "allow_nan",
            "cls",
            "indent",
            "separators",
            "default",
            "sort_keys",
        ];
        for (name, _) in &args.named {
            if !NAMES.contains(&&**name) {
                let why =
                    format!("JSONEncoder.__init__() got an unexpected keyword argument '{name}'");
                return Err(self.type_err(why));
            }
        }
        let value = match (args.pos.len(), args.pos.first()) {
            (1, Some(value)) => value.clone(),
            (0, _) => {
                let why = "dumps() missing 1 required positional argument: 'obj'";
                return Err(self.type_err(why));
            }
            (n, _) => {
                let why = format!("dumps() takes 1 positional argument but {n} were given");
                return Err(self.type_err(why));
            }
        };
        let given = |name: &str| args.name(name).filter(|v| !v.is_none()).cloned();
        if given("cls").is_some() {
            let why = "json.dumps(cls=...) is not there for plugins: give a function with \
                       `default=` that turns an object into a dict or text";
            return Err(self.type_err(why));
        }
        let on =
            |vm: &Self, name: &str, other: bool| args.name(name).map_or(other, |v| vm.is_truthy(v));
        let indent = match given("indent").map(|v| self.plain(v)) {
            Some(PyVal::Str(text)) => Some(text),
            Some(value) => {
                let n = usize::try_from(self.whole_arg(&value)?).unwrap_or(0);
                if n > 1000 {
                    return Err(self.value_err("`indent` is too large"));
                }
                Some(" ".repeat(n))
            }
            None => None,
        };
        let (mut comma, mut colon) = (", ".to_string(), ": ".to_string());
        if indent.is_some() {
            comma = ",".to_string();
        }
        if let Some(both) = given("separators") {
            match self.to_vec(&both)?.as_slice() {
                [PyVal::Str(a), PyVal::Str(b)] => (comma, colon) = (a.clone(), b.clone()),
                _ => return Err(self.type_err("`separators` must be two texts")),
            }
        }
        let style = Style {
            indent,
            comma,
            colon,
            sort_keys: on(self, "sort_keys", false),
            skip_keys: on(self, "skipkeys", false),
            ascii: on(self, "ensure_ascii", true),
            allow_nan: on(self, "allow_nan", true),
        };
        let default = given("default");
        let mut instead = HashMap::new();
        loop {
            let mut writer = Writer::new(&self.heap, &style, &instead, default.is_some());
            let result = writer.value(&value);
            let (out, items) = (std::mem::take(&mut writer.out), writer.items);
            let unknown = std::mem::take(&mut writer.unknown);
            self.consume_fuel(items / 8 + out.len() as u64 / 256)?;
            if let Err((kind, why)) = result {
                let why = if why.is_empty() || why == "keys" {
                    self.no_json(&value, &instead, why == "keys")
                } else {
                    why
                };
                return Err(self.runtime_err(kind, why));
            }
            if unknown.is_empty() {
                return self.new_text(out);
            }
            let Some(default) = &default else {
                return self.new_text(out);
            };
            for id in unknown {
                if let std::collections::hash_map::Entry::Vacant(place) = instead.entry(id) {
                    let new = self.call1(default, PyVal::Handle(id), host.as_deref_mut())?;
                    place.insert(new);
                }
            }
        }
    }

    /// The text of the error about the first value in it that JSON does not know.
    fn no_json(&self, value: &PyVal, instead: &HashMap<ObjId, PyVal>, keys: bool) -> String {
        let mut left = vec![value.clone()];
        let mut seen = std::collections::HashSet::new();
        while let Some(value) = left.pop() {
            let value = self.plain(value);
            match (&value, self.heap.of(&value)) {
                (PyVal::Tuple(_), _) | (_, Some(HeapObj::List(_))) => {
                    if let PyVal::Handle(id) = &value
                        && !seen.insert(*id)
                    {
                        continue;
                    }
                    left.extend(self.all_of(&value).unwrap_or_default().into_iter().rev());
                }
                (PyVal::Handle(id), Some(HeapObj::Dict(entries))) => {
                    if !seen.insert(*id) {
                        continue;
                    }
                    let wrong = entries.iter().find_map(|(k, _)| match k {
                        PyKey::Object(key)
                            if !matches!(key.same, Same::Big(_) | Same::Value(_)) =>
                        {
                            Some(k.to_val())
                        }
                        _ => None,
                    });
                    if let (true, Some(key)) = (keys, wrong) {
                        let of = self.type_name(&key);
                        return format!("keys must be str, int, float, bool or None, not {of}");
                    }
                    left.extend(entries.iter().rev().map(|(_, v)| v.clone()));
                }
                (PyVal::Handle(id), obj) if !matches!(obj, Some(HeapObj::BigInt(_))) => {
                    match instead.get(id) {
                        Some(value) if seen.insert(*id) => left.push(value.clone()),
                        Some(_) => {}
                        None if keys => {}
                        None => {
                            let of = self.type_name(&value);
                            return format!("Object of type {of} is not JSON serializable");
                        }
                    }
                }
                _ => {}
            }
        }
        "Object is not JSON serializable".to_string()
    }

    fn loads(&mut self, args: &Args, host: Host) -> Res {
        const KNOWN: [&str; 5] = [
            "object_hook",
            "object_pairs_hook",
            "parse_float",
            "parse_int",
            "strict",
        ];
        for (name, _) in &args.named {
            if !KNOWN.contains(&&**name) {
                let why =
                    format!("JSONDecoder.__init__() got an unexpected keyword argument '{name}'");
                return Err(self.type_err(why));
            }
        }
        let value = self.plain(args.at(0));
        let text = match (&value, self.heap.of(&value)) {
            (PyVal::Str(text), _) => text.clone(),
            (_, Some(HeapObj::Bytes(bytes))) => {
                let bytes = bytes.to_vec();
                let text = self.decode(&bytes, "utf-8", "strict")?;
                self.val_to_str(&text)
            }
            _ => {
                let of = self.type_name(&value);
                let why = format!("the JSON object must be str, bytes or bytearray, not {of}");
                return Err(self.type_err(why));
            }
        };
        self.consume_fuel(text.len() as u64 / 256)?;
        let hook = |name: &str| args.name(name).filter(|v| !v.is_none()).cloned();
        let mut reader = Reader {
            text,
            at: 0,
            object_hook: hook("object_hook"),
            pairs_hook: hook("object_pairs_hook"),
            parse_float: hook("parse_float"),
            parse_int: hook("parse_int"),
        };
        if reader.text.starts_with('\u{feff}') {
            return reader.wrong(self, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0);
        }
        reader.space();
        let value = reader.value(self, 0, host)?;
        reader.space();
        if reader.at < reader.text.len() {
            return reader.wrong(self, "Extra data", reader.at);
        }
        Ok(value)
    }
}

pub(crate) static JSON: &[Native] = &[
    func("json.dumps", 0, ANY, NAMES, |vm, a, host| {
        vm.dumps(&a, host)
    }),
    func("json.loads", 1, 1, NAMES, |vm, a, host| vm.loads(&a, host)),
    func("json.dump", 0, ANY, NAMES, |vm, _, _| {
        let why = "a plugin has no files of the computer: use `json.dumps(value)` and keep the \
                   text in `mod.storage`";
        Err(vm.runtime_err("PermissionError", why))
    }),
    func("json.load", 0, ANY, NAMES, |vm, _, _| {
        let why = "a plugin has no files of the computer: use `json.loads(mod.read_file(name))`";
        Err(vm.runtime_err("PermissionError", why))
    }),
];
