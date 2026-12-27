//! The functions and types of Python that are written in Rust, and how they are called.

use crate::ast::{BinOp, CmpOp};
use crate::error::PyError;
use crate::number::Num;
use crate::run::LONG;
use crate::shared::Keys;
use crate::value::{
    Has, HeapObj, Kind, Name, NativeObjKind, ObjId, PyIter, PyKey, PyVal, Same, UNBOUND,
};
use crate::vm::{Host, PyVm, Res};

pub(crate) use crate::methods::methods;

/// The arguments of a call.
#[derive(Debug, Clone, Default)]
pub struct Args {
    pub pos: Vec<PyVal>,
    pub named: Vec<(Name, PyVal)>,
}

impl Args {
    pub fn of(pos: Vec<PyVal>) -> Self {
        Self {
            pos,
            named: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pos.is_empty() && self.named.is_empty()
    }

    /// The argument at this place, if it was given.
    pub fn get(&self, at: usize) -> Option<&PyVal> {
        self.pos.get(at).filter(|v| !v.is_unbound())
    }

    /// The same, `None` if it was not.
    pub fn at(&self, at: usize) -> PyVal {
        self.get(at).cloned().unwrap_or(PyVal::None)
    }

    pub fn name(&self, name: &str) -> Option<&PyVal> {
        self.named
            .iter()
            .find(|(n, _)| **n == *name)
            .map(|(_, v)| v)
    }

    /// The arguments behind the first `count`.
    pub fn after(mut self, count: usize) -> Self {
        self.pos.drain(..count.min(self.pos.len()));
        self
    }
}

pub type Call = for<'v, 'h, 'b> fn(&'v mut PyVm, Args, Host<'h, 'b>) -> Res;

/// Any number of arguments.
pub const ANY: usize = usize::MAX;
/// Any names of arguments.
pub const NAMES: &[&str] = &["**"];

/// A function of the interpreter.
pub struct Native {
    pub name: &'static str,
    /// The type it is a method of.
    pub kind: Kind,
    pub method: bool,
    least: usize,
    /// The most arguments by their place.
    most: usize,
    /// The names that arguments have, empty for one that has none. Those behind `most` are given
    /// by name only.
    names: &'static [&'static str],
    call: Call,
}

impl std::fmt::Debug for Native {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl Native {
    /// The name without that of its module.
    pub fn short(&self) -> &'static str {
        self.name.rsplit('.').next().unwrap_or(self.name)
    }

    /// How many arguments it takes by their place, the object of a method too.
    pub fn most(&self) -> Option<usize> {
        (self.most != ANY).then(|| self.most + usize::from(self.method))
    }
}

pub const fn func(
    name: &'static str,
    least: usize,
    most: usize,
    names: &'static [&'static str],
    call: Call,
) -> Native {
    Native {
        name,
        kind: Kind::Object,
        method: false,
        least,
        most,
        names,
        call,
    }
}

pub const fn method(
    kind: Kind,
    name: &'static str,
    least: usize,
    most: usize,
    names: &'static [&'static str],
    call: Call,
) -> Native {
    Native {
        name,
        kind,
        method: true,
        least,
        most,
        names,
        call,
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Those that take whole numbers, for which an object may have an `__index__`, and where: the
/// first and the last place among the arguments.
const WHOLE: [(&str, usize, usize); 18] = [
    ("range", 0, 2),
    ("chr", 0, 0),
    ("round", 1, 1),
    ("center", 0, 0),
    ("ljust", 0, 0),
    ("rjust", 0, 0),
    ("zfill", 0, 0),
    ("rotate", 0, 0),
    ("insert", 0, 0),
    ("pop", 0, 0),
    ("find", 1, 2),
    ("rfind", 1, 2),
    ("index", 1, 2),
    ("rindex", 1, 2),
    ("startswith", 1, 2),
    ("endswith", 1, 2),
    ("random.randrange", 0, 2),
    ("random.randint", 0, 1),
];

impl PyVm {
    pub(crate) fn call_native(&mut self, native: &'static Native, args: Args, host: Host) -> Res {
        let mut args = self.checked(native, args)?;
        let mut host = host;
        // Most methods of a text look at all of it.
        let texts = args.pos.iter().filter_map(PyVal::as_str);
        let long: usize = texts.map(str::len).filter(|len| *len > LONG).sum();
        if long > 0 {
            self.consume_fuel(long as u64 / 512)?;
        }
        if native.kind == Kind::Deque
            && !matches!(native.name, "copy" | "count" | "index")
            && !native.name.starts_with("__")
            && let Some(PyVal::Handle(id)) = args.pos.first()
            && let Some(HeapObj::Deque { changes, .. }) = self.heap.get_mut(*id)
        {
            *changes = changes.wrapping_add(1);
        }
        if args.pos.len() > usize::from(native.method)
            && args.pos.iter().any(|v| matches!(v, PyVal::Handle(_)))
            && native.kind != Kind::Dict
            && let Some((_, from, to)) = WHOLE.iter().find(|w| w.0 == native.name)
        {
            let own = usize::from(native.method);
            for value in args.pos.iter_mut().take(own + to + 1).skip(own + from) {
                if let Some(whole) = self.asked_index(value, host.as_deref_mut())? {
                    *value = whole;
                }
            }
        }
        let value = (native.call)(self, args, host)?;
        self.counted(value)
    }

    /// What the `__index__` of an object gives, `None` without one.
    pub(crate) fn asked_index(&mut self, value: &PyVal, host: Host) -> Res<Option<PyVal>> {
        if !matches!(self.heap.of(value), Some(HeapObj::Instance(_))) {
            return Ok(None);
        }
        let Some(whole) = self.call_special(value, "__index__", Vec::new(), host)? else {
            return Ok(None);
        };
        if self.index_of(&whole).is_none() {
            let of = self.type_name(&whole);
            return Err(self.type_err(format!("__index__ returned non-int (type {of})")));
        }
        Ok(Some(whole))
    }

    /// Puts the arguments where the function looks for them.
    fn checked(&mut self, native: &'static Native, mut args: Args) -> Res<Args> {
        let own = usize::from(native.method);
        if native.method {
            let Some(receiver) = args.pos.first() else {
                let why = format!(
                    "unbound method {}() needs an argument",
                    self.native_name(native)
                );
                return Err(self.type_err(why));
            };
            if native.kind != Kind::Object {
                let kind = self.kind_of(receiver);
                if kind != native.kind && (kind, native.kind) != (Kind::Bool, Kind::Int) {
                    let (name, kind) = (native.name, native.kind.name());
                    let of = self.type_name(receiver);
                    let why = format!(
                        "descriptor '{name}' for '{kind}' objects doesn't apply to a '{of}' object"
                    );
                    return Err(self.type_err(why));
                }
                if native.kind != Kind::Exception {
                    args.pos[0] = self.plain(std::mem::replace(&mut args.pos[0], PyVal::None));
                }
            }
        }
        let given = args.pos.len() - own;
        if let Some(name) = native.name.strip_prefix("random.")
            && native.names.iter().any(|n| !n.is_empty())
        {
            self.python_args(name, native, &args)?;
        }
        if given > native.most || native.names.is_empty() && given < native.least {
            return Err(self.wrong_count(native, given));
        }
        if native.names.is_empty() {
            if !args.named.is_empty() {
                let name = self.native_name(native);
                return Err(self.type_err(format!("{name}() takes no keyword arguments")));
            }
            return Ok(args);
        }
        let any = native.names == NAMES;
        if native.most == ANY || any {
            let wrong = args
                .named
                .iter()
                .find(|(n, _)| !any && !native.names.contains(&&**n));
            if let Some((name, _)) = wrong {
                return Err(self.unknown_name(native, name));
            }
            if given < native.least {
                return Err(self.wrong_count(native, given));
            }
            return Ok(args);
        }
        let all = native.names.len() + own;
        args.pos.resize(all.max(args.pos.len()), UNBOUND);
        for (name, value) in std::mem::take(&mut args.named) {
            let at = native
                .names
                .iter()
                .position(|n| **n == *name && !n.is_empty());
            let Some(at) = at else {
                return Err(self.unknown_name(native, &name));
            };
            if at < given {
                let of = native.name;
                let why = format!(
                    "argument for {of}() given by name ('{name}') and position ({})",
                    at + 1
                );
                return Err(self.type_err(why));
            }
            args.pos[at + own] = value;
        }
        for at in 0..native.least {
            if args.pos[at + own].is_unbound() {
                let (of, name) = (native.name, native.names[at]);
                if name.is_empty() {
                    return Err(self.wrong_count(native, given));
                }
                let why = format!("{of}() missing required argument '{name}' (pos {})", at + 1);
                return Err(self.type_err(why));
            }
        }
        Ok(args)
    }

    /// The functions of `random` are written in Python in CPython, and so are their errors.
    fn python_args(&self, name: &str, native: &Native, args: &Args) -> Res<()> {
        let (least, most, given) = (native.least, native.most, args.pos.len());
        let of = format!("Random.{name}()");
        if given > most {
            let takes = match least == most {
                true => format!("{}", most + 1),
                false => format!("from {} to {}", least + 1, most + 1),
            };
            let why = format!(
                "{of} takes {takes} positional arguments but {} were given",
                given + 1
            );
            return Err(self.type_err(why));
        }
        if let Some((name, _)) = args
            .named
            .iter()
            .find(|(n, _)| !native.names.contains(&&**n))
        {
            let why = format!("{of} got an unexpected keyword argument '{name}'");
            return Err(self.type_err(why));
        }
        let there = |name: &&&str| args.named.iter().any(|(n, _)| **n == ***name);
        let missing: Vec<String> = native.names[..least]
            .iter()
            .skip(given)
            .filter(|n| !there(n))
            .map(|n| format!("'{n}'"))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let count = missing.len();
        let why = format!(
            "{of} missing {count} required positional argument{}: {}",
            plural(count),
            missing.join(" and ")
        );
        Err(self.type_err(why))
    }

    pub(crate) fn native_name(&self, native: &Native) -> String {
        match native.method && native.kind != Kind::Object {
            true => format!("{}.{}", native.kind.name(), native.name),
            false => native.name.to_string(),
        }
    }

    fn unknown_name(&self, native: &Native, name: &str) -> PyError {
        let of = if native.name == "sorted" {
            "sort"
        } else {
            native.short()
        };
        self.type_err(format!(
            "{of}() got an unexpected keyword argument '{name}'"
        ))
    }

    fn wrong_count(&self, native: &Native, given: usize) -> PyError {
        let (least, most, name) = (native.least, native.most, native.short());
        let full = self.native_name(native);
        let named = native.names.iter().any(|n| !n.is_empty()) && native.names != NAMES;
        self.type_err(if named && most != ANY && native.kind != Kind::Type {
            if most == 0 {
                format!("{name}() takes no positional arguments")
            } else if native.names.len() > most {
                format!(
                    "{name} expected {most} argument{}, got {given}",
                    plural(most)
                )
            } else if given < least {
                let s = plural(least);
                format!("{name}() takes at least {least} positional argument{s} ({given} given)")
            } else {
                format!(
                    "{name}() takes at most {most} argument{} ({given} given)",
                    plural(most)
                )
            }
        } else if native.name == "object" {
            "object() takes no arguments".to_string()
        } else if most == 0 {
            format!("{full}() takes no arguments ({given} given)")
        } else if least == 1 && most == 1 && native.kind != Kind::Type {
            format!("{full}() takes exactly one argument ({given} given)")
        } else if least == most {
            format!(
                "{name} expected {most} argument{}, got {given}",
                plural(most)
            )
        } else if given < least {
            format!(
                "{name} expected at least {least} argument{}, got {given}",
                plural(least)
            )
        } else {
            format!(
                "{name} expected at most {most} argument{}, got {given}",
                plural(most)
            )
        })
    }

    /// Calls a class of the interpreter.
    pub(crate) fn make_native(&mut self, id: ObjId, mut args: Args, mut host: Host) -> Res {
        let Some(class) = self.class(id) else {
            return Err(self.type_err("a class is needed"));
        };
        let kind = class.base;
        if kind == Kind::Exception {
            let mut id = id;
            if let [PyVal::Int(number), _, ..] = &args.pos[..]
                && self.exceptions.get("OSError") == Some(&id)
            {
                id = match number {
                    1 | 13 => self.exceptions["PermissionError"],
                    2 => self.exceptions["FileNotFoundError"],
                    3 => self.exceptions["ProcessLookupError"],
                    4 => self.exceptions["InterruptedError"],
                    10 => self.exceptions["ChildProcessError"],
                    11 => self.exceptions["BlockingIOError"],
                    17 => self.exceptions["FileExistsError"],
                    20 => self.exceptions["NotADirectoryError"],
                    21 => self.exceptions["IsADirectoryError"],
                    32 => self.exceptions["BrokenPipeError"],
                    _ => id,
                };
            }
            const NAMED: [&str; 3] = ["name", "path", "obj"];
            let named = std::mem::take(&mut args.named);
            if named.iter().any(|(n, _)| !NAMED.contains(&&**n)) {
                let name = self.class_name(id);
                return Err(self.type_err(format!("{name}() takes no keyword arguments")));
            }
            let exc = self.new_instance_of(id, &args, host.as_deref_mut())?;
            for (name, value) in named {
                self.set_attr(&exc, &name, value, host.as_deref_mut())?;
            }
            return Ok(exc);
        }
        match TYPES.iter().find(|native| native.name == kind.name()) {
            Some(native) => self.call_native(native, args, host),
            None => {
                let name = self.class_name(id);
                Err(self.type_err(format!("cannot create '{name}' instances")))
            }
        }
    }

    /// Fills an object of a class derived from a list, dict, set or deque.
    pub(crate) fn fill_inner(&mut self, object: &PyVal, args: Args, host: Host) -> Res<()> {
        let inner = self.plain(object.clone());
        let made = self.make_native(self.kind_id(self.kind_of(&inner)), args, host)?;
        let (PyVal::Handle(from), PyVal::Handle(to)) = (made, inner) else {
            return Ok(());
        };
        let empty = HeapObj::List(Vec::new());
        let obj = self
            .heap
            .get_mut(from)
            .map(|obj| std::mem::replace(obj, empty));
        if let (Some(obj), Some(place)) = (obj, self.heap.get_mut(to)) {
            *place = obj;
        }
        Ok(())
    }

    fn sum(&mut self, items: &PyVal, start: PyVal, mut host: Host) -> Res {
        let kind = match self.kind_of(&start) {
            Kind::Str => Some("strings [use ''.join(seq) instead]"),
            Kind::Bytes => Some("bytes [use b''.join(seq) instead]"),
            _ => None,
        };
        if let Some(what) = kind {
            return Err(self.type_err(format!("sum() can't sum {what}")));
        }
        let it = self.iter(items.clone(), host.as_deref_mut())?;
        let mut total = start;
        // What the additions of floats have lost, as CPython counts it.
        let mut lost = 0.0;
        while let Some(item) = self.next(&it, host.as_deref_mut())? {
            self.consume_fuel(1)?;
            let other = match &item {
                PyVal::Float(x) => Some(*x),
                PyVal::Int(n) => Some(*n as f64),
                _ => None,
            };
            if let (PyVal::Float(sum), Some(x)) = (&mut total, other) {
                let next = *sum + x;
                lost += match sum.abs() >= x.abs() {
                    true => (*sum - next) + x,
                    false => (x - next) + *sum,
                };
                *sum = next;
                continue;
            }
            if let PyVal::Float(sum) = &mut total {
                if lost.is_finite() {
                    *sum += lost;
                }
                lost = 0.0;
            }
            total = self.binary(BinOp::Add, total, item, host.as_deref_mut())?;
        }
        if let PyVal::Float(sum) = &mut total
            && lost != 0.0
            && lost.is_finite()
        {
            *sum += lost;
        }
        Ok(total)
    }

    fn least_or_most(&mut self, name: &str, args: Args, mut host: Host) -> Res {
        let op = if name == "min" { CmpOp::Lt } else { CmpOp::Gt };
        let key = args.name("key").filter(|k| !k.is_none()).cloned();
        let default = args.name("default").cloned();
        let one = args.pos.len() == 1;
        if !one && default.is_some() {
            let why =
                format!("Cannot specify a default for {name}() with multiple positional arguments");
            return Err(self.type_err(why));
        }
        let from = match one {
            true => args.pos[0].clone(),
            false => self.new_tuple(args.pos)?,
        };
        let it = self.iter(from, host.as_deref_mut())?;
        let mut best: Option<(PyVal, PyVal)> = None;
        while let Some(item) = self.next(&it, host.as_deref_mut())? {
            self.consume_fuel(1)?;
            let by = match &key {
                Some(key) => self.call1(key, item.clone(), host.as_deref_mut())?,
                None => item.clone(),
            };
            let better = match &best {
                Some((old, _)) => self.is_ordered(op, &by, old, host.as_deref_mut())?,
                None => true,
            };
            if better {
                best = Some((by, item));
            }
        }
        match (best, default) {
            (Some((_, item)), _) => Ok(item),
            (None, Some(default)) => Ok(default),
            _ => Err(self.value_err(format!("{name}() iterable argument is empty"))),
        }
    }

    fn print(&mut self, args: &Args, mut host: Host) -> Res<()> {
        let part = |vm: &Self, name: &str, other: &str| match args.name(name) {
            None | Some(PyVal::None) => Ok(other.to_string()),
            Some(PyVal::Str(text)) => Ok(text.clone()),
            Some(value) => {
                let of = vm.type_name(value);
                Err(vm.type_err(format!("{name} must be None or a string, not {of}")))
            }
        };
        let (sep, end) = (part(self, "sep", " ")?, part(self, "end", "\n")?);
        if args.name("file").is_some_and(|f| !f.is_none()) {
            return Err(self.value_err("print() writes to the log of the server, not to a file"));
        }
        let mut text = String::new();
        for (at, value) in args.pos.iter().enumerate() {
            if at > 0 {
                text.push_str(&sep);
            }
            text.push_str(&self.text_of(value, false, host.as_deref_mut())?);
            if text.len() + self.line.0.len() > crate::vm::MAX_STR_LEN {
                return Err(self.too_long(text.len()));
            }
        }
        text.push_str(&end);
        self.made(text.len())?;
        self.line.0.push_str(&text);
        if self.line.0.ends_with('\n') {
            let mut line = std::mem::take(&mut self.line.0);
            line.pop();
            self.say(line, host);
        }
        Ok(())
    }

    /// `hash(value)`.
    pub(crate) fn hash(&mut self, value: &PyVal, host: Host) -> Res<i64> {
        let key = self.key_of(value, host)?;
        self.consume_fuel(key.approx_size() as u64 / 256)?;
        Ok(hash_of(&key))
    }

    fn id(&self, value: &PyVal) -> i64 {
        match value {
            PyVal::Handle(id) => id.0 as i64 * 64 + 0x1_0000,
            PyVal::None => 16,
            PyVal::Bool(b) => 32 + i64::from(*b) * 16,
            PyVal::Int(n) => (n.wrapping_mul(32) & 0x7fff_ffff_ffff) + (1 << 47),
            PyVal::Float(x) => (x.to_bits() >> 17) as i64 + (1 << 48),
            other => {
                let shown = self.val_to_repr(other);
                (hash_text(shown.as_bytes()) & 0x7fff_ffff_ffff) | (1 << 49)
            }
        }
    }

    pub(crate) fn dir(&mut self, value: &PyVal) -> Res<Vec<String>> {
        let of_dict = |entries: &[(PyKey, PyVal)]| {
            let names = entries.iter().filter_map(|(k, _)| match k {
                PyKey::Str(k) => Some(k.clone()),
                _ => None,
            });
            names.collect::<Vec<String>>()
        };
        let mut names = match self.heap.of(value) {
            Some(HeapObj::Instance(obj)) => match obj.dict.and_then(|d| self.heap.get(d)) {
                Some(HeapObj::Dict(entries)) => of_dict(entries),
                _ => obj.attrs.iter().map(|(n, _)| n.to_string()).collect(),
            },
            Some(HeapObj::Function(f)) => f.attrs.iter().map(|(n, _)| n.to_string()).collect(),
            Some(HeapObj::Lib(at)) => self.space(at + 1).iter().map(|(n, _)| n.clone()).collect(),
            Some(HeapObj::Native(NativeObjKind::Module { attrs, .. })) => {
                attrs.keys().cloned().collect()
            }
            _ => Vec::new(),
        };
        let class = match (value, self.heap.of(value)) {
            (PyVal::Handle(id), Some(HeapObj::Class(_))) => *id,
            _ => self.class_of(value),
        };
        if self.kind_of(value) != Kind::Module {
            for id in self.class(class).map_or(Vec::new(), |c| c.mro.clone()) {
                if let Some(class) = self.class(id) {
                    names.extend(class.attrs.iter().map(|(n, _)| n.to_string()));
                }
            }
        }
        names.sort();
        names.dedup();
        self.consume_fuel(names.len() as u64 / 8)?;
        Ok(names)
    }

    pub(crate) fn callable(&self, value: &PyVal) -> bool {
        match self.heap.of(value) {
            Some(HeapObj::Instance(obj)) => self.class_attr(obj.class_id, "__call__").is_some(),
            Some(HeapObj::Alias(alias)) => !alias.union,
            Some(HeapObj::Native(NativeObjKind::Decorator(_))) => true,
            Some(
                HeapObj::Function(_)
                | HeapObj::BoundMethod { .. }
                | HeapObj::Builtin(_)
                | HeapObj::BoundBuiltin { .. }
                | HeapObj::NativeFn(_)
                | HeapObj::BoundNativeMethod { .. }
                | HeapObj::Class(_)
                | HeapObj::StaticMethod(_),
            ) => true,
            _ => false,
        }
    }

    fn attr_name(&self, value: &PyVal) -> Res<String> {
        value.as_str().map(str::to_string).ok_or_else(|| {
            let of = self.type_name(value);
            self.type_err(format!("attribute name must be string, not '{of}'"))
        })
    }

    fn radix(&mut self, value: &PyVal, spec: &str, mut host: Host) -> Res {
        let own = self.call_special(value, "__index__", Vec::new(), host.take())?;
        let value = own.unwrap_or_else(|| self.plain(value.clone()));
        match self.num(&value) {
            Some(n @ (Num::Int(_) | Num::Big(_))) => {
                let n = n.big().unwrap_or_default();
                self.consume_fuel(n.parts() as u64 / 8)?;
                let text = crate::format::format_int(&n, spec, "int");
                let text = text.map_err(|why| self.value_err(why))?;
                self.new_text(text)
            }
            _ => {
                let of = self.type_name(&value);
                let why = format!("'{of}' object cannot be interpreted as an integer");
                Err(self.type_err(why))
            }
        }
    }

    fn class_test(&mut self, class: &PyVal, of: &PyVal, mut host: Host) -> Res<bool> {
        let PyVal::Handle(id) = class else {
            return Err(self.type_err("issubclass() arg 1 must be a class"));
        };
        if self.class(*id).is_none() {
            return Err(self.type_err("issubclass() arg 1 must be a class"));
        }
        match (of, self.heap.of(of)) {
            (PyVal::Tuple(all), _) => {
                self.consume_fuel(all.len() as u64 / 16)?;
                for one in all {
                    if self.class_test(class, one, host.as_deref_mut())? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            (_, Some(HeapObj::Alias(alias))) if alias.union => {
                let all = PyVal::tuple(alias.args.clone());
                self.class_test(class, &all, host)
            }
            (PyVal::Handle(asked), Some(HeapObj::Class(asked_class))) => {
                let meta = asked_class.meta;
                if meta != self.kind_id(Kind::Type)
                    && let Some(check) = self.type_attr(meta, "__subclasscheck__")
                    && matches!(self.heap.of(&check), Some(HeapObj::Function(_)))
                {
                    let args = Args::of(vec![of.clone(), class.clone()]);
                    let answer = self.call(&check, args, host.as_deref_mut())?;
                    return self.truth(&answer, host);
                }
                Ok(self.is_subclass(*id, *asked))
            }
            (_, Some(HeapObj::NativeFn(_))) => Ok(false),
            _ => {
                let why = "issubclass() arg 2 must be a class, a tuple of classes, or a union";
                Err(self.type_err(why))
            }
        }
    }

    /// Whether objects of a class have a hash.
    pub(crate) fn can_hash(&self, id: ObjId) -> bool {
        self.class(id).is_some_and(|class| {
            let without = matches!(
                class.base,
                Kind::List | Kind::Dict | Kind::Set | Kind::Deque
            );
            class.has & Has::NO_HASH == 0 && (!without || class.has & Has::HASH != 0)
        })
    }

    /// `super()` in a method: its class, and its first argument.
    fn super_here(&mut self) -> Res {
        let none = "super(): no arguments";
        let Some(frame) = self.frames.last() else {
            return Err(self.runtime_err("RuntimeError", none));
        };
        let (code, base) = (std::sync::Arc::clone(&frame.code), frame.base as usize);
        if code.params.positional.is_empty() {
            return Err(self.runtime_err("RuntimeError", none));
        }
        let opened = |vm: &Self, value: &PyVal| match vm.heap.of(value) {
            Some(HeapObj::Cell(value)) => value.clone(),
            _ => value.clone(),
        };
        let first = code.params.count();
        let place = code.locals[first..first + code.free]
            .iter()
            .position(|n| **n == *"__class__");
        let class = place.map(|at| opened(self, &self.stack[base + first + at]));
        let receiver = opened(self, &self.stack[base]);
        match class {
            None => Err(self.runtime_err("RuntimeError", "super(): __class__ cell not found")),
            Some(class) if class.is_unbound() => {
                Err(self.runtime_err("RuntimeError", "super(): empty __class__ cell"))
            }
            Some(_) if receiver.is_unbound() => {
                Err(self.runtime_err("RuntimeError", "super(): arg[0] deleted"))
            }
            Some(class) => self.new_super(&class, &receiver),
        }
    }

    /// `super(class, object)`.
    fn new_super(&mut self, class: &PyVal, receiver: &PyVal) -> Res {
        let PyVal::Handle(id) = class else {
            return Err(self.type_err("super() argument 1 must be a type"));
        };
        if self.class(*id).is_none() {
            return Err(self.type_err("super() argument 1 must be a type"));
        }
        let kind = match receiver {
            PyVal::Handle(of) if self.class(*of).is_some() && self.is_subclass(*of, *id) => *of,
            _ => self.class_of(receiver),
        };
        if !self.is_subclass(kind, *id) {
            let (of, class) = (self.type_name(receiver), self.class_name(*id));
            let why = format!(
                "super(type, obj): obj (instance of {of}) is not an instance or subtype of type \
                 ({class})."
            );
            return Err(self.type_err(why));
        }
        self.new_obj(HeapObj::Super {
            class: *id,
            receiver: receiver.clone(),
            kind,
        })
    }

    fn new_whole(&mut self, value: &PyVal, base: Option<&PyVal>, mut host: Host) -> Res {
        let inner = self.plain(value.clone());
        if let Some(base) = base {
            let text = match (&inner, self.heap.of(&inner)) {
                (PyVal::Str(text), _) => text.clone(),
                (_, Some(HeapObj::Bytes(bytes))) => bytes.iter().map(|b| char::from(*b)).collect(),
                _ => {
                    let why = "int() can't convert non-string with explicit base";
                    return Err(self.type_err(why));
                }
            };
            let base = self.whole_arg(base)?;
            return self.parse_int(&text, base);
        }
        for name in ["__int__", "__index__"] {
            if let Some(value) = self.call_special(value, name, Vec::new(), host.as_deref_mut())? {
                return match self.num(&value) {
                    Some(Num::Int(n)) => Ok(PyVal::Int(n)),
                    Some(Num::Big(_)) => Ok(value),
                    _ => {
                        let of = self.type_name(&value);
                        Err(self.type_err(format!("{name} returned non-int (type {of})")))
                    }
                };
            }
        }
        match (self.num(&inner), &inner) {
            (Some(Num::Int(n)), _) => Ok(PyVal::Int(n)),
            (Some(Num::Big(_)), _) => Ok(inner),
            (Some(Num::Float(x)), _) => self.whole_of(x),
            (_, PyVal::Str(text)) => self.parse_int(text, 10),
            _ => {
                if let Some(HeapObj::Bytes(bytes)) = self.heap.of(&inner) {
                    let text: String = bytes.iter().map(|b| char::from(*b)).collect();
                    return self.parse_int(&text, 10);
                }
                let of = self.type_name(value);
                let why = format!(
                    "int() argument must be a string, a bytes-like object or a real number, not \
                     '{of}'"
                );
                Err(self.type_err(why))
            }
        }
    }

    fn new_float(&mut self, value: &PyVal, mut host: Host) -> Res {
        for name in ["__float__", "__index__"] {
            if let Some(value) = self.call_special(value, name, Vec::new(), host.as_deref_mut())? {
                return self.float_arg(&value).map(PyVal::Float);
            }
        }
        let inner = self.plain(value.clone());
        match (self.num(&inner), &inner) {
            (Some(n), _) => self.float_of(&n).map(PyVal::Float),
            (_, PyVal::Str(text)) => self.parse_float(text).map(PyVal::Float),
            _ if matches!(self.heap.of(&inner), Some(HeapObj::Bytes(_))) => {
                let bytes = match self.heap.of(&inner) {
                    Some(HeapObj::Bytes(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
                    _ => String::new(),
                };
                self.parse_float(&bytes).map(PyVal::Float).map_err(|_| {
                    let shown = self.val_to_repr(&inner);
                    self.value_err(format!("could not convert string to float: {shown}"))
                })
            }
            _ => {
                let of = self.type_name(value);
                let why = format!("float() argument must be a string or a real number, not '{of}'");
                Err(self.type_err(why))
            }
        }
    }

    fn new_bytes(&mut self, args: &Args, mut host: Host) -> Res {
        let Some(from) = args.get(0) else {
            return self.new_obj(HeapObj::Bytes([].into()));
        };
        let own = self.call_special(from, "__bytes__", Vec::new(), host.as_deref_mut())?;
        let from = own.unwrap_or_else(|| self.plain(from.clone()));
        if let PyVal::Str(text) = &from {
            let Some(name) = args.get(1) else {
                return Err(self.type_err("string argument without an encoding"));
            };
            let name = self.val_to_str(name);
            let errors = args
                .get(2)
                .map_or("strict".to_string(), |e| self.val_to_str(e));
            return self.encode(text, &name, &errors);
        }
        if args.get(1).is_some() || args.get(2).is_some() {
            return Err(self.type_err("encoding without a string argument"));
        }
        if let Some(HeapObj::Bytes(_)) = self.heap.of(&from) {
            return Ok(from);
        }
        if let Some(count) = self.index_of(&from) {
            let count = usize::try_from(count).map_err(|_| self.value_err("negative count"))?;
            if count > crate::vm::MAX_STR_LEN {
                return Err(self.too_long(count));
            }
            return self.new_obj(HeapObj::Bytes(vec![0; count].into()));
        }
        if self.num(&from).is_some() || from.is_none() {
            let of = self.type_name(&from);
            return Err(self.type_err(format!("cannot convert '{of}' object to bytes")));
        }
        let items = self.collect_items(&from, host)?;
        let mut bytes = Vec::with_capacity(items.len());
        for item in items {
            let byte = u8::try_from(self.whole_arg(&item)?);
            bytes.push(byte.map_err(|_| self.value_err("bytes must be in range(0, 256)"))?);
        }
        self.new_obj(HeapObj::Bytes(bytes.into()))
    }

    /// The end of an iterator as an error.
    pub(crate) fn stop(&mut self, value: PyVal) -> PyError {
        let args = if value.is_none() {
            Vec::new()
        } else {
            vec![value]
        };
        self.err_with("StopIteration", args)
    }
}

/// A number for a text that is the same in each run.
fn hash_text(text: &[u8]) -> i64 {
    let step = |n: u64, b: &u8| (n ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    (text.iter().fold(0xcbf2_9ce4_8422_2325, step) >> 2) as i64
}

const PRIME: u64 = (1 << 61) - 1;

/// The hash of a float is that of the equal fraction, as in CPython.
fn hash_float(x: f64) -> i64 {
    if !x.is_finite() {
        return match (x.is_nan(), x > 0.0) {
            (true, _) => 0,
            (_, true) => 314_159,
            _ => -314_159,
        };
    }
    let bits = x.to_bits();
    let (field, part) = (bits >> 52 & 0x7ff, bits & ((1 << 52) - 1));
    let (whole, power) = match field {
        0 => (part, -1074),
        n => (part | 1 << 52, n as i64 - 1075),
    };
    let turn = power.rem_euclid(61) as u32;
    let n = u128::from(whole % PRIME) << turn;
    let n = (n % u128::from(PRIME)) as i64;
    if x < 0.0 { -n } else { n }
}

pub(crate) fn hash_row(keys: &[PyKey]) -> i64 {
    const P1: u64 = 11_400_714_785_074_694_791;
    const P2: u64 = 14_029_467_366_897_019_727;
    const P5: u64 = 2_870_177_450_012_600_261;
    let mix = |n: u64, k: &PyKey| {
        let n = n.wrapping_add((hash_of(k) as u64).wrapping_mul(P2));
        n.rotate_left(31).wrapping_mul(P1)
    };
    let all = keys.iter().fold(P5, mix);
    let all = all.wrapping_add(keys.len() as u64 ^ (P5 ^ 3_527_539));
    if all == u64::MAX {
        1_546_275_796
    } else {
        all as i64
    }
}

/// The order of the members does not count.
pub(crate) fn hash_members(keys: &[PyKey]) -> i64 {
    keys.iter().fold(keys.len() as i64 * 1927, |n, k| {
        n.wrapping_add(hash_of(k).wrapping_mul(0x9E37_79B1) >> 3)
    })
}

pub(crate) fn hash_of(key: &PyKey) -> i64 {
    let whole = |n: i64| {
        let rest = (n.unsigned_abs() % PRIME) as i64;
        if n < 0 { -rest } else { rest }
    };
    let hash = match key {
        PyKey::None => 0xfca8_6420,
        PyKey::Bool(b) => i64::from(*b),
        PyKey::Int(n) | PyKey::Whole(n) => whole(*n),
        PyKey::FloatBits(bits) => hash_float(f64::from_bits(*bits)),
        PyKey::Str(text) if text.is_empty() => 0,
        PyKey::Str(text) => hash_text(text.as_bytes()),
        PyKey::Tuple(keys) => keys.hash(),
        PyKey::Object(key) => match &key.same {
            Same::Player(slot) => 0x5_0000 + i64::from(*slot),
            Same::Entity(entity) => 0x6_0000 + entity,
            Same::Object(id) => id.0 as i64 * 4 + 0x1000,
            Same::Big(n) => {
                let rest = n.rest_by(PRIME) as i64;
                if n.is_negative() { -rest } else { rest }
            }
            Same::Bytes(bytes) if bytes.is_empty() => 0,
            Same::Bytes(bytes) => hash_text(bytes),
            Same::Frozen(keys) => keys.hash(),
            Same::Value(inner) => hash_of(inner),
            Same::Hashed(n) => *n,
        },
    };
    if hash == -1 { -2 } else { hash }
}

impl Kind {
    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

/// Functions of Python that plugins do not have, and what to do instead.
const CLOSED: &[(&str, &str)] = &[
    (
        "open",
        "a plugin has no files of the computer: read its own with `mod.read_file(name)`, and keep \
         values in `mod.storage`",
    ),
    (
        "eval",
        "a plugin cannot run a text as a program: for data use `json.loads(text)`",
    ),
    (
        "exec",
        "a plugin cannot run a text as a program: call a function instead",
    ),
    (
        "compile",
        "a plugin cannot run a text as a program: call a function instead",
    ),
    (
        "input",
        "there is nobody at a keyboard of the server: take the words of a player with \
         `@mod.chat_command(...)`",
    ),
    (
        "__import__",
        "write `import name` in the first lines of the plugin",
    ),
    (
        "globals",
        "keep the values in a dict of your own, or name the variables with `global`",
    ),
    ("locals", "keep the values in a dict of your own"),
    ("breakpoint", "use `print(...)` and look into the log"),
    ("help", "see the documentation of the plugins"),
    ("exit", "use `return`, or `raise` an error"),
    ("quit", "use `return`, or `raise` an error"),
    ("bytearray", "use a `list` of numbers, or `bytes`"),
    ("memoryview", "use `bytes`"),
    ("complex", "use two floats, or a tuple of them"),
];

fn closed(vm: &PyVm, name: &str) -> PyError {
    let known = CLOSED.iter().find(|(n, _)| *n == name);
    let why = known.map_or("", |(_, why)| why);
    let kind = if name == "open" {
        "PermissionError"
    } else {
        "RuntimeError"
    };
    vm.runtime_err(kind, format!("plugins do not have `{name}()`: {why}"))
}

/// The function of a type; `kind` is only there for the texts of errors.
const fn new(
    name: &'static str,
    least: usize,
    most: usize,
    names: &'static [&'static str],
    call: Call,
) -> Native {
    Native {
        name,
        kind: Kind::Type,
        method: false,
        least,
        most,
        names,
        call,
    }
}

/// The types: what their names make when they are called.
static TYPES: &[Native] = &[
    new("object", 0, 0, &[], |vm, _, _| {
        let id = vm.kind_id(Kind::Object);
        vm.new_instance(id, &[])
    }),
    new("type", 0, ANY, NAMES, |vm, a, host| match a.pos.len() {
        1 => vm.type_value(&a.pos[0]),
        3 => {
            let id = vm.kind_id(Kind::Type);
            vm.type_new(id, a, host)
        }
        _ => Err(vm.type_err("type() takes 1 or 3 arguments")),
    }),
    new("bool", 0, 1, &[], |vm, a, host| match a.get(0) {
        Some(value) => vm.truth(value, host).map(PyVal::Bool),
        None => Ok(PyVal::Bool(false)),
    }),
    new("int", 0, 2, &["", "base"], |vm, a, host| match a.get(0) {
        Some(value) => vm.new_whole(value, a.get(1), host),
        None => Ok(PyVal::Int(0)),
    }),
    new("float", 0, 1, &[], |vm, a, host| match a.get(0) {
        Some(value) => vm.new_float(value, host),
        None => Ok(PyVal::Float(0.0)),
    }),
    new(
        "str",
        0,
        3,
        &["object", "encoding", "errors"],
        |vm, a, host| {
            let Some(value) = a.get(0) else {
                return Ok(PyVal::text(""));
            };
            if a.get(1).is_some() || a.get(2).is_some() {
                let bytes = match vm.heap.of(value) {
                    Some(HeapObj::Bytes(bytes)) => bytes.clone(),
                    _ if matches!(value, PyVal::Str(_)) => {
                        return Err(vm.type_err("decoding str is not supported"));
                    }
                    _ => {
                        let of = vm.type_name(value);
                        let why = format!("decoding to str: need a bytes-like object, {of} found");
                        return Err(vm.type_err(why));
                    }
                };
                let name = a.get(1).map_or("utf-8".to_string(), |v| vm.val_to_str(v));
                let errors = a.get(2).map_or("strict".to_string(), |v| vm.val_to_str(v));
                return vm.decode(&bytes, &name, &errors);
            }
            let text = vm.text_of(value, false, host)?;
            vm.new_text(text)
        },
    ),
    new(
        "bytes",
        0,
        3,
        &["source", "encoding", "errors"],
        |vm, a, host| vm.new_bytes(&a, host),
    ),
    new("tuple", 0, 1, &[], |vm, a, host| match a.get(0) {
        Some(value @ PyVal::Tuple(_)) => Ok(value.clone()),
        Some(value) => {
            let items = vm.collect_items(value, host)?;
            vm.new_tuple(items)
        }
        None => Ok(PyVal::tuple(Vec::new())),
    }),
    new("list", 0, 1, &[], |vm, a, host| {
        let items = match a.get(0) {
            Some(value) => vm.collect_items(value, host)?,
            None => Vec::new(),
        };
        vm.new_list(items)
    }),
    new("dict", 0, 1, NAMES, |vm, a, mut host| {
        let dict = vm.new_dict(Vec::new())?;
        if let Some(from) = a.get(0) {
            vm.merge(&dict, from, host.as_deref_mut())?;
        }
        for (name, value) in a.named {
            let key = PyKey::Str(name.to_string());
            vm.put_key(&dict, key, value, host.as_deref_mut())?;
        }
        Ok(dict)
    }),
    new("set", 0, 1, &[], |vm, a, host| {
        let keys = match a.get(0) {
            Some(value) => vm.collect_keys(value, host)?,
            None => Vec::new(),
        };
        vm.new_obj(HeapObj::Set(keys))
    }),
    new("frozenset", 0, 1, &[], |vm, a, host| {
        let keys = match a.get(0) {
            Some(value) if matches!(vm.heap.of(value), Some(HeapObj::FrozenSet(_))) => {
                return Ok(value.clone());
            }
            Some(value) => vm.collect_keys(value, host)?,
            None => Vec::new(),
        };
        vm.new_obj(HeapObj::FrozenSet(Keys::members(keys)))
    }),
    new("range", 1, 3, &[], |vm, a, _| {
        let mut n = Vec::new();
        for value in &a.pos {
            let whole = vm.whole_arg(value)?;
            if let Some(Num::Big(_)) = vm.num(value) {
                let why = "range() takes no numbers beyond 9223372036854775807 here";
                return Err(vm.runtime_err("OverflowError", why));
            }
            n.push(whole);
        }
        let (start, stop, step) = match n[..] {
            [stop] => (0, stop, 1),
            [start, stop] => (start, stop, 1),
            _ => (n[0], n[1], n[2]),
        };
        if step == 0 {
            return Err(vm.value_err("range() arg 3 must not be zero"));
        }
        vm.new_obj(HeapObj::Range { start, stop, step })
    }),
    new("slice", 1, 3, &[], |vm, a, _| {
        let parts = match a.pos.len() {
            1 => [PyVal::None, a.at(0), PyVal::None],
            _ => [a.at(0), a.at(1), a.at(2)],
        };
        vm.new_obj(HeapObj::Slice(Box::new(parts)))
    }),
    new(
        "property",
        0,
        4,
        &["fget", "fset", "fdel", "doc"],
        |vm, a, _| {
            let parts = [a.at(0), a.at(1), a.at(2), a.at(3)];
            vm.new_obj(HeapObj::Property(Box::new(parts)))
        },
    ),
    new("staticmethod", 1, 1, &[], |vm, a, _| {
        vm.new_obj(HeapObj::StaticMethod(a.at(0)))
    }),
    new("classmethod", 1, 1, &[], |vm, a, _| {
        vm.new_obj(HeapObj::ClassMethod(a.at(0)))
    }),
    new("super", 0, 2, &[], |vm, a, _| match a.pos.len() {
        0 => vm.super_here(),
        2 => vm.new_super(&a.pos[0], &a.pos[1]),
        _ => Err(vm.type_err("super() needs a class and an object, or nothing")),
    }),
    new("deque", 0, 2, &["iterable", "maxlen"], |vm, a, host| {
        let most = match a.get(1) {
            None | Some(PyVal::None) => None,
            Some(n) => match usize::try_from(vm.whole_arg(n)?) {
                Ok(n) => Some(n),
                Err(_) => return Err(vm.value_err("maxlen must be non-negative")),
            },
        };
        let items = match a.get(0) {
            Some(value) => vm.collect_items(value, host)?,
            None => Vec::new(),
        };
        vm.new_deque(items, most)
    }),
    new("zip", 0, ANY, &["strict"], |vm, a, mut host| {
        let strict = match a.name("strict") {
            Some(value) => vm.truth(value, host.as_deref_mut())?,
            None => false,
        };
        let mut inners = Vec::new();
        for value in a.pos {
            inners.push(vm.iter(value, host.as_deref_mut())?);
        }
        let all = inners.clone();
        let inside: Vec<&PyVal> = all.iter().collect();
        vm.new_iter(PyIter::Zip { inners, strict }, &inside)
    }),
    new("map", 0, ANY, &["strict"], |vm, a, mut host| {
        if a.pos.len() < 2 {
            return Err(vm.type_err("map() must have at least two arguments."));
        }
        if a.name("strict").is_some_and(|v| vm.is_truthy(v)) {
            let why = "map() has no `strict` here: go through `zip(..., strict=True)`";
            return Err(vm.value_err(why));
        }
        let mut inners = Vec::new();
        for value in &a.pos[1..] {
            inners.push(vm.iter(value.clone(), host.as_deref_mut())?);
        }
        let func = a.at(0);
        let all = inners.clone();
        let inside: Vec<&PyVal> = all.iter().collect();
        vm.new_iter(PyIter::Map { func, inners }, &inside)
    }),
    new("filter", 2, 2, &[], |vm, a, host| {
        let inner = vm.iter(a.at(1), host)?;
        let iter = PyIter::Filter {
            func: a.at(0),
            inner: inner.clone(),
        };
        vm.new_iter(iter, &[&inner])
    }),
    new("enumerate", 1, 2, &["iterable", "start"], |vm, a, host| {
        let next = a.get(1).cloned().unwrap_or(PyVal::Int(0));
        vm.whole_arg(&next)?;
        let inner = vm.iter(a.at(0), host)?;
        let iter = PyIter::Enumerate {
            inner: inner.clone(),
            next,
        };
        vm.new_iter(iter, &[&inner])
    }),
    new("reversed", 1, 1, &[], |vm, a, host| {
        vm.reversed(&a.pos[0], host)
    }),
    new("NoneType", 0, 0, &[], |_, _, _| Ok(PyVal::None)),
    new("ellipsis", 0, 0, &[], |vm, _, _| Ok(vm.ellipsis.clone())),
    new("NotImplementedType", 0, 0, &[], |vm, _, _| {
        Ok(vm.not_implemented.clone())
    }),
];

static FUNCTIONS: &[Native] = &[
    func("abs", 1, 1, &[], |vm, a, host| {
        let value = &a.pos[0];
        if let Some(value) = vm.call_special(value, "__abs__", Vec::new(), host)? {
            return Ok(value);
        }
        match vm.num(value) {
            Some(Num::Float(x)) => Ok(PyVal::Float(x.abs())),
            Some(Num::Int(n)) if n != i64::MIN => Ok(PyVal::Int(n.abs())),
            Some(n) => {
                let n = n.big().unwrap_or_default().abs();
                vm.new_int(n)
            }
            None => {
                let of = vm.type_name(value);
                Err(vm.type_err(format!("bad operand type for abs(): '{of}'")))
            }
        }
    }),
    func("all", 1, 1, &[], |vm, a, mut host| {
        let it = vm.iter(a.at(0), host.as_deref_mut())?;
        while let Some(item) = vm.next(&it, host.as_deref_mut())? {
            vm.consume_fuel(1)?;
            if !vm.truth(&item, host.as_deref_mut())? {
                return Ok(PyVal::Bool(false));
            }
        }
        Ok(PyVal::Bool(true))
    }),
    func("any", 1, 1, &[], |vm, a, mut host| {
        let it = vm.iter(a.at(0), host.as_deref_mut())?;
        while let Some(item) = vm.next(&it, host.as_deref_mut())? {
            vm.consume_fuel(1)?;
            if vm.truth(&item, host.as_deref_mut())? {
                return Ok(PyVal::Bool(true));
            }
        }
        Ok(PyVal::Bool(false))
    }),
    func("ascii", 1, 1, &[], |vm, a, host| {
        let text = vm.text_of(&a.pos[0], true, host)?;
        vm.consume_fuel(text.len() as u64 / 64)?;
        vm.new_text(crate::text::ascii(&text))
    }),
    func("bin", 1, 1, &[], |vm, a, host| {
        vm.radix(&a.pos[0], "#b", host)
    }),
    func("callable", 1, 1, &[], |vm, a, _| {
        Ok(PyVal::Bool(vm.callable(&a.pos[0])))
    }),
    func("chr", 1, 1, &[], |vm, a, _| {
        let n = vm.whole_arg(&a.pos[0])?;
        match u32::try_from(n).ok().filter(|n| *n < 0x11_0000) {
            Some(n) => match char::from_u32(n) {
                Some(c) => Ok(PyVal::text(c)),
                None => Err(vm.value_err("chr() arg is only half of a letter (0xd800 to 0xdfff)")),
            },
            None => Err(vm.value_err("chr() arg not in range(0x110000)")),
        }
    }),
    func("delattr", 2, 2, &[], |vm, a, host| {
        let name = vm.attr_name(&a.pos[1])?;
        vm.del_attr(&a.pos[0], &name, host)?;
        Ok(PyVal::None)
    }),
    func("dir", 0, 1, &[], |vm, a, mut host| {
        let names = match a.get(0) {
            Some(value) => {
                let own = vm.call_special(value, "__dir__", Vec::new(), host.as_deref_mut())?;
                if let Some(names) = own {
                    let names = vm.collect_items(&names, host.as_deref_mut())?;
                    let names = vm.sort(names, None, false, host)?;
                    return vm.new_list(names);
                }
                vm.dir(value)?
            }
            None => {
                let mut names: Vec<String> = vm.globals.iter().map(|(n, _)| n.clone()).collect();
                names.sort();
                names
            }
        };
        vm.new_list(names.into_iter().map(PyVal::Str).collect())
    }),
    func("divmod", 2, 2, &[], |vm, a, mut host| {
        let (x, y) = (a.at(0), a.at(1));
        for (one, name, other) in [(&x, "__divmod__", &y), (&y, "__rdivmod__", &x)] {
            let args = vec![other.clone()];
            if let Some(value) = vm.call_special(one, name, args, host.as_deref_mut())? {
                return Ok(value);
            }
        }
        let numbers = vm.num(&x).is_some() && vm.num(&y).is_some();
        let objects = [&x, &y]
            .iter()
            .any(|v| matches!(vm.heap.of(v), Some(HeapObj::Instance(_))));
        if !numbers && !objects {
            let (x, y) = (vm.type_name(&x), vm.type_name(&y));
            let why = format!("unsupported operand type(s) for divmod(): '{x}' and '{y}'");
            return Err(vm.type_err(why));
        }
        let div = vm.binary(BinOp::FloorDiv, x.clone(), y.clone(), host.as_deref_mut())?;
        let rest = vm.binary(BinOp::Mod, x, y, host)?;
        Ok(PyVal::tuple(vec![div, rest]))
    }),
    func("format", 1, 2, &[], |vm, a, host| {
        let spec = match a.get(1) {
            None => "",
            Some(PyVal::Str(spec)) => spec,
            Some(other) => {
                let of = vm.type_name(other);
                return Err(vm.type_err(format!("format() argument 2 must be str, not {of}")));
            }
        };
        let text = vm.formatted(a.at(0), None, spec, host)?;
        vm.new_text(text)
    }),
    func("getattr", 2, 3, &[], |vm, a, host| {
        let name = vm.attr_name(&a.pos[1])?;
        match a.get(2) {
            None => vm.get_attr(&a.pos[0], &name, host),
            Some(other) => {
                let found = vm.try_attr(&a.pos[0], &name, host)?;
                Ok(found.unwrap_or_else(|| other.clone()))
            }
        }
    }),
    func("hasattr", 2, 2, &[], |vm, a, host| {
        let name = vm.attr_name(&a.pos[1])?;
        Ok(PyVal::Bool(vm.try_attr(&a.pos[0], &name, host)?.is_some()))
    }),
    func("hash", 1, 1, &[], |vm, a, host| {
        vm.hash(&a.pos[0], host).map(PyVal::Int)
    }),
    func("hex", 1, 1, &[], |vm, a, host| {
        vm.radix(&a.pos[0], "#x", host)
    }),
    func("id", 1, 1, &[], |vm, a, _| Ok(PyVal::Int(vm.id(&a.pos[0])))),
    func("isinstance", 2, 2, &[], |vm, a, host| {
        match vm.is_instance(&a.pos[0], &a.pos[1], host)? {
            Some(yes) => Ok(PyVal::Bool(yes)),
            None => {
                let why = "isinstance() arg 2 must be a type, a tuple of types, or a union";
                Err(vm.type_err(why))
            }
        }
    }),
    func("issubclass", 2, 2, &[], |vm, a, host| {
        vm.class_test(&a.pos[0], &a.pos[1], host).map(PyVal::Bool)
    }),
    func("iter", 1, 2, &[], |vm, a, host| match a.get(1) {
        None => vm.iter(a.at(0), host),
        Some(until) => {
            if !vm.callable(&a.pos[0]) {
                return Err(vm.type_err("iter(v, w): v must be callable"));
            }
            let iter = PyIter::Call {
                func: a.at(0),
                until: until.clone(),
            };
            vm.new_iter(iter, &[])
        }
    }),
    func("len", 1, 1, &[], |vm, a, host| {
        vm.len_of(&a.pos[0], host).map(|n| PyVal::Int(n as i64))
    }),
    func("max", 1, ANY, &["key", "default"], |vm, a, host| {
        vm.least_or_most("max", a, host)
    }),
    func("min", 1, ANY, &["key", "default"], |vm, a, host| {
        vm.least_or_most("min", a, host)
    }),
    func("next", 1, 2, &[], |vm, a, host| {
        let it = &a.pos[0];
        // What a generator returns is the value of the exception.
        if let PyVal::Handle(id) = it
            && matches!(vm.heap.get(*id), Some(HeapObj::Generator(_)))
        {
            return match (vm.advance(*id, PyVal::None, host)?, a.get(1)) {
                (Ok(value), _) => Ok(value),
                (Err(_), Some(other)) => Ok(other.clone()),
                (Err(value), None) => Err(vm.stop(value)),
            };
        }
        let given = if vm.special(it, "__next__").is_some() {
            match vm.call_special(it, "__next__", Vec::new(), host) {
                Err(error) if error.exception_kind() == "StopIteration" && a.get(1).is_some() => {
                    None
                }
                other => other?,
            }
        } else {
            vm.next(it, host)?
        };
        match (given, a.get(1)) {
            (Some(value), _) => Ok(value),
            (None, Some(other)) => Ok(other.clone()),
            (None, None) => Err(vm.stop(PyVal::None)),
        }
    }),
    func("oct", 1, 1, &[], |vm, a, host| {
        vm.radix(&a.pos[0], "#o", host)
    }),
    func("ord", 1, 1, &[], |vm, a, _| {
        let value = vm.plain(a.at(0));
        let letters: Vec<i64> = match (&value, vm.heap.of(&value)) {
            (PyVal::Str(text), _) => text.chars().take(2).map(|c| c as i64).collect(),
            (_, Some(HeapObj::Bytes(bytes))) => bytes.iter().map(|b| (*b).into()).collect(),
            _ => {
                let of = vm.type_name(&value);
                let why = format!("ord() expected string of length 1, but {of} found");
                return Err(vm.type_err(why));
            }
        };
        match letters[..] {
            [one] => Ok(PyVal::Int(one)),
            _ => {
                let len = vm.len_of(&value, None)?;
                let why = format!("ord() expected a character, but string of length {len} found");
                Err(vm.type_err(why))
            }
        }
    }),
    func("pow", 2, 3, &["base", "exp", "mod"], |vm, a, host| {
        let Some(by) = a.get(2).filter(|m| !m.is_none()) else {
            return vm.binary(BinOp::Pow, a.at(0), a.at(1), host);
        };
        match (vm.num(&a.pos[0]), vm.num(&a.pos[1]), vm.num(by)) {
            (Some(x), Some(y), Some(m)) => vm.power_mod(&x, &y, &m),
            _ => {
                let [x, y, m] = [0, 1, 2].map(|at| vm.type_name(&a.at(at)));
                let why =
                    format!("unsupported operand type(s) for ** or pow(): '{x}', '{y}', '{m}'");
                Err(vm.type_err(why))
            }
        }
    }),
    func(
        "print",
        0,
        ANY,
        &["sep", "end", "file", "flush"],
        |vm, a, host| {
            vm.print(&a, host)?;
            Ok(PyVal::None)
        },
    ),
    func("repr", 1, 1, &[], |vm, a, host| {
        let text = vm.text_of(&a.pos[0], true, host)?;
        vm.new_text(text)
    }),
    func("round", 1, 2, &["number", "ndigits"], |vm, a, host| {
        let value = &a.pos[0];
        let digits = a.get(1).filter(|d| !d.is_none()).cloned();
        let args = digits.iter().cloned().collect();
        if let Some(value) = vm.call_special(value, "__round__", args, host)? {
            return Ok(value);
        }
        let Some(n) = vm.num(value) else {
            let of = vm.type_name(value);
            return Err(vm.type_err(format!("type {of} doesn't define __round__ method")));
        };
        let digits = match digits {
            Some(digits) => Some(vm.whole_arg(&digits)?),
            None => None,
        };
        vm.rounded(&n, digits)
    }),
    func("setattr", 3, 3, &[], |vm, a, host| {
        let name = vm.attr_name(&a.pos[1])?;
        vm.set_attr(&a.pos[0], &name, a.at(2), host)?;
        Ok(PyVal::None)
    }),
    func(
        "sorted",
        1,
        1,
        &["", "key", "reverse"],
        |vm, a, mut host| {
            let items = vm.collect_items(&a.pos[0], host.as_deref_mut())?;
            let reverse = match a.get(2) {
                Some(value) => vm.truth(value, host.as_deref_mut())?,
                None => false,
            };
            let key = a.get(1).filter(|k| !k.is_none());
            let items = vm.sort(items, key, reverse, host)?;
            vm.new_list(items)
        },
    ),
    func("sum", 1, 2, &["", "start"], |vm, a, host| {
        let start = a.get(1).cloned().unwrap_or(PyVal::Int(0));
        vm.sum(&a.pos[0], start, host)
    }),
    func("vars", 0, 1, &[], |vm, a, host| match a.get(0) {
        Some(value) => match vm.try_attr(value, "__dict__", host)? {
            Some(dict) => Ok(dict),
            None => Err(vm.type_err("vars() argument must have __dict__ attribute")),
        },
        None => Err(closed(vm, "locals")),
    }),
];

macro_rules! closed_functions {
    ($($name:literal)*) => {
        &[$(func($name, 0, ANY, NAMES, |vm, _, _| Err(closed(vm, $name)))),*]
    };
}

static CLOSED_FUNCTIONS: &[Native] = closed_functions![
    "open" "eval" "exec" "compile" "input" "__import__" "globals" "locals" "breakpoint" "help"
    "exit" "quit" "bytearray" "memoryview" "complex"
];

/// Puts the functions and types into the VM.
pub(crate) fn install(vm: &mut PyVm) -> Res<()> {
    for native in FUNCTIONS.iter().chain(CLOSED_FUNCTIONS) {
        let value = vm.native_fn(native)?;
        vm.builtins.insert(native.name.to_string(), value);
    }
    const HIDDEN: [&str; 4] = ["NoneType", "ellipsis", "NotImplementedType", "deque"];
    for native in TYPES.iter().filter(|n| !HIDDEN.contains(&n.name)) {
        if let Some((kind, _)) = Kind::ALL.iter().find(|(_, name)| *name == native.name) {
            let class = PyVal::Handle(vm.kind_id(*kind));
            vm.builtins.insert(native.name.to_string(), class);
        }
    }
    let (no, dots) = (vm.not_implemented.clone(), vm.ellipsis.clone());
    vm.builtins.insert("NotImplemented".to_string(), no);
    vm.builtins.insert("Ellipsis".to_string(), dots);
    vm.builtins
        .insert("__debug__".to_string(), PyVal::Bool(true));
    Ok(())
}
