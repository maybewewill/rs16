//! The methods of the types of the interpreter.

use std::collections::HashSet;

use crate::ast::{BinOp, CmpOp, UnaryOp};
use crate::bigint::BigInt;
use crate::builtins::{ANY, Args, NAMES, Native, func, method};
use crate::error::PyError;
use crate::number::Num;
use crate::shared::Keys;
use crate::text::{self, is_space};
use crate::value::{HeapObj, Kind, ObjId, PyKey, PyVal, View};
use crate::vm::{Host, MAX_STR_LEN, PyVm, Res};

/// The object that a method is called on.
fn id_of(args: &Args) -> ObjId {
    match args.pos.first() {
        Some(PyVal::Handle(id)) => *id,
        _ => ObjId(usize::MAX),
    }
}

fn text_arg(vm: &PyVm, args: &Args, at: usize, of: &str) -> Res<String> {
    let value = vm.plain(args.at(at));
    match value {
        PyVal::Str(text) => Ok(text),
        other => {
            let kind = vm.type_name(&other);
            // These two do not say which argument.
            let place = if of.starts_with("remove") {
                String::new()
            } else {
                format!(" {at}")
            };
            Err(vm.type_err(format!("{of} argument{place} must be str, not {kind}")))
        }
    }
}

/// The text of the object itself.
fn own(args: &Args) -> &str {
    args.pos.first().and_then(PyVal::as_str).unwrap_or("")
}

fn letters(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    }
}

/// The letters `from..to`.
fn cut(text: &str, from: usize, to: usize) -> &str {
    if text.is_ascii() {
        return text.get(from..to).unwrap_or("");
    }
    let place = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(at, _)| at);
    text.get(place(from)..place(to)).unwrap_or("")
}

fn split_by(text: &str, sep: &str, most: usize, right: bool) -> Vec<String> {
    let most = most.saturating_add(1);
    match right {
        false => text.splitn(most, sep).map(str::to_string).collect(),
        true => {
            let mut all: Vec<String> = text.rsplitn(most, sep).map(str::to_string).collect();
            all.reverse();
            all
        }
    }
}

fn split_spaces(text: &str, most: usize, right: bool) -> Vec<String> {
    let mut out = Vec::new();
    if right {
        let mut rest = text.trim_end_matches(is_space);
        while !rest.is_empty() {
            let place = rest.char_indices().rev().find(|(_, c)| is_space(*c));
            match place {
                Some((at, c)) if out.len() < most => {
                    out.push(rest[at + c.len_utf8()..].to_string());
                    rest = rest[..at].trim_end_matches(is_space);
                }
                _ => {
                    let all = if out.len() < most {
                        rest.trim_start_matches(is_space)
                    } else {
                        rest
                    };
                    out.push(all.to_string());
                    break;
                }
            }
        }
        out.reverse();
        return out;
    }
    let mut rest = text.trim_start_matches(is_space);
    while !rest.is_empty() {
        match rest.find(is_space) {
            Some(at) if out.len() < most => {
                out.push(rest[..at].to_string());
                rest = rest[at..].trim_start_matches(is_space);
            }
            _ => {
                out.push(rest.to_string());
                break;
            }
        }
    }
    out
}

impl PyVm {
    /// The places `from` and `to` of a search in a sequence.
    fn bounds(&mut self, args: &Args, at: usize, len: usize) -> Res<Option<(usize, usize)>> {
        let place = |value: Option<&PyVal>, other: usize| -> Res<usize> {
            let Some(value) = value.filter(|v| !v.is_none()) else {
                return Ok(other);
            };
            let Some(n) = self.index_of(value) else {
                let why = "slice indices must be integers or None or have an __index__ method";
                return Err(self.type_err(why));
            };
            let n = if n < 0 {
                n.saturating_add(len as i64).max(0)
            } else {
                n
            };
            Ok(usize::try_from(n).unwrap_or(usize::MAX))
        };
        let from = place(args.get(at), 0)?;
        let to = place(args.get(at + 1), len)?.min(len);
        Ok((from <= to).then_some((from, to)))
    }

    /// Where `text.find(part)` is, as the number of a letter.
    fn find_text(&mut self, args: &Args, name: &str, last: bool) -> Res<Option<usize>> {
        let part = text_arg(self, args, 1, &format!("{name}()"))?;
        let text = own(args);
        self.consume_fuel(text.len() as u64 / 256)?;
        let len = letters(text);
        let Some((from, to)) = self.bounds(args, 2, len)? else {
            return Ok(None);
        };
        let inside = cut(text, from, to);
        let place = if last {
            inside.rfind(&part)
        } else {
            inside.find(&part)
        };
        Ok(place.map(|at| from + letters(&inside[..at])))
    }

    fn texts(&mut self, parts: Vec<String>) -> Res {
        self.may_have(parts.len())?;
        let bytes: usize = parts.iter().map(String::len).sum();
        self.consume_fuel(parts.len() as u64 / 8 + bytes as u64 / 1024)?;
        self.new_list(parts.into_iter().map(PyVal::Str).collect())
    }

    fn split_text(&mut self, args: &Args, right: bool) -> Res {
        let most = match args.get(2) {
            Some(most) => usize::try_from(self.whole_arg(most)?).unwrap_or(usize::MAX),
            None => usize::MAX,
        };
        let text = own(args);
        let parts = match self.plain(args.at(1)) {
            PyVal::None => split_spaces(text, most, right),
            PyVal::Str(sep) if sep.is_empty() => return Err(self.value_err("empty separator")),
            PyVal::Str(sep) => split_by(text, &sep, most, right),
            other => {
                let of = self.type_name(&other);
                return Err(self.type_err(format!("must be str or None, not {of}")));
            }
        };
        self.texts(parts)
    }

    /// `strip` on the left, on the right or on both sides.
    fn strip(&mut self, args: &Args, name: &str, left: bool, right: bool) -> Res {
        let mut text = own(args);
        self.consume_fuel(text.len() as u64 / 256)?;
        let chars = match self.plain(args.at(1)) {
            PyVal::None => None,
            PyVal::Str(chars) => Some(chars),
            _ => return Err(self.type_err(format!("{name} arg must be None or str"))),
        };
        // The ASCII letters as bits, and the others.
        let (mut ascii, mut others) = (0u128, HashSet::new());
        for c in chars.iter().flat_map(|all| all.chars()) {
            match c.is_ascii() {
                true => ascii |= 1 << c as u32,
                false => {
                    others.insert(c);
                }
            }
        }
        if !others.is_empty() {
            self.consume_fuel(text.len() as u64 / 128)?;
        }
        let gone = |c: char| match c.is_ascii() {
            _ if chars.is_none() => is_space(c),
            true => ascii >> c as u32 & 1 == 1,
            false => others.contains(&c),
        };
        if left {
            text = text.trim_start_matches(gone);
        }
        if right {
            text = text.trim_end_matches(gone);
        }
        self.new_text(text.to_string())
    }

    /// `startswith` and `endswith`.
    fn begins(&mut self, args: &Args, end: bool) -> Res {
        let text = own(args);
        let Some((from, to)) = self.bounds(args, 2, letters(text))? else {
            return Ok(PyVal::Bool(false));
        };
        let inside = cut(text, from, to);
        let test = |part: &str| {
            if end {
                inside.ends_with(part)
            } else {
                inside.starts_with(part)
            }
        };
        let name = if end { "endswith" } else { "startswith" };
        match &args.pos[1] {
            PyVal::Str(part) => Ok(PyVal::Bool(test(part))),
            PyVal::Tuple(parts) => {
                for part in parts {
                    let PyVal::Str(part) = part else {
                        let of = self.type_name(part);
                        let why = format!("tuple for {name} must only contain str, not {of}");
                        return Err(self.type_err(why));
                    };
                    if test(part) {
                        return Ok(PyVal::Bool(true));
                    }
                }
                Ok(PyVal::Bool(false))
            }
            other => {
                let of = self.type_name(other);
                let why = format!("{name} first arg must be str or a tuple of str, not {of}");
                Err(self.type_err(why))
            }
        }
    }

    /// `ljust` (0), `rjust` (1) and `center` (2).
    fn pad_text(&mut self, args: &Args, side: u8) -> Res {
        let width = usize::try_from(self.whole_arg(&args.pos[1])?).unwrap_or(0);
        let fill = match args.get(2) {
            None => ' ',
            Some(PyVal::Str(fill)) => match fill.chars().collect::<Vec<_>>()[..] {
                [one] => one,
                _ => {
                    let why = "The fill character must be exactly one character long";
                    return Err(self.type_err(why));
                }
            },
            Some(other) => {
                let of = self.type_name(other);
                let why = format!("The fill character must be a unicode character, not {of}");
                return Err(self.type_err(why));
            }
        };
        let text = own(args);
        let missing = width.saturating_sub(letters(text));
        if missing.saturating_mul(fill.len_utf8()) > MAX_STR_LEN {
            return Err(self.too_long(missing));
        }
        let left = match side {
            0 => 0,
            1 => missing,
            _ => missing / 2 + (missing & width & 1),
        };
        let blank = |count: usize| fill.to_string().repeat(count);
        self.new_text(format!("{}{text}{}", blank(left), blank(missing - left)))
    }

    fn replace_text(&mut self, args: &Args) -> Res {
        let text = own(args);
        let old = text_arg(self, args, 1, "replace()")?;
        let new = text_arg(self, args, 2, "replace()")?;
        let most = match args.get(3) {
            Some(most) => usize::try_from(self.whole_arg(most)?).unwrap_or(usize::MAX),
            None => usize::MAX,
        };
        let count = text.matches(old.as_str()).count().min(most);
        self.consume_fuel(text.len() as u64 / 256 + count as u64 / 64)?;
        let len = text.len().saturating_add(count.saturating_mul(new.len()));
        let len = len.saturating_sub(count * old.len());
        if len > MAX_STR_LEN {
            return Err(self.too_long(len));
        }
        self.new_text(text.replacen(old.as_str(), &new, count))
    }

    fn join(&mut self, args: &Args, host: Host) -> Res {
        let items = match self.collect_items(&args.pos[1], host) {
            Err(error)
                if error.exception_kind() == "TypeError"
                    && error.message_text().ends_with("object is not iterable") =>
            {
                return Err(self.type_err("can only join an iterable"));
            }
            other => other?,
        };
        let sep = own(args);
        let mut out = String::new();
        for (at, item) in items.iter().enumerate() {
            let part = match self.heap.of(item) {
                Some(_) => self.plain(item.clone()),
                None => PyVal::None,
            };
            let Some(part) = item.as_str().or(part.as_str()) else {
                let of = self.type_name(item);
                let why = format!("sequence item {at}: expected str instance, {of} found");
                return Err(self.type_err(why));
            };
            if at > 0 {
                out.push_str(sep);
            }
            out.push_str(part);
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        self.consume_fuel(items.len() as u64 / 16)?;
        self.new_text(out)
    }

    fn translate(&mut self, args: &Args, mut host: Host) -> Res {
        let table = &args.pos[1];
        let mut out = String::new();
        for c in own(args).chars() {
            self.consume_fuel(1)?;
            let to = match self.get_item(table, &PyVal::Int(c as i64), host.as_deref_mut()) {
                Err(error) if matches!(error.exception_kind(), "KeyError" | "IndexError") => {
                    out.push(c);
                    continue;
                }
                other => other?,
            };
            match to {
                PyVal::None => {}
                PyVal::Str(text) => out.push_str(&text),
                PyVal::Int(n) => match u32::try_from(n).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => {
                        let why = "character mapping must be in range(0x110000)";
                        return Err(self.value_err(why));
                    }
                },
                _ => {
                    let why = "character mapping must return integer, None or str";
                    return Err(self.type_err(why));
                }
            }
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        self.new_text(out)
    }

    fn make_trans(&mut self, args: &Args) -> Res {
        let table = self.new_dict(Vec::new())?;
        if args.get(1).is_none() {
            let entries = match self.heap.of(&args.pos[0]) {
                Some(HeapObj::Dict(entries)) => entries.clone(),
                _ => {
                    let why = "if you give only one argument to maketrans it must be a dict";
                    return Err(self.type_err(why));
                }
            };
            for (key, value) in entries {
                let key = match &key {
                    PyKey::Str(text) => match text.chars().collect::<Vec<_>>()[..] {
                        [one] => PyKey::Int(one as i64),
                        _ => {
                            let why = "string keys in translate table must be of length 1";
                            return Err(self.value_err(why));
                        }
                    },
                    PyKey::Int(_) => key,
                    _ => {
                        let why = "keys in translate table must be strings or integers";
                        return Err(self.type_err(why));
                    }
                };
                self.put_key(&table, key, value, None)?;
            }
            return Ok(table);
        }
        let from: Vec<char> = text_arg(self, args, 0, "maketrans()")?.chars().collect();
        let to: Vec<char> = text_arg(self, args, 1, "maketrans()")?.chars().collect();
        if from.len() != to.len() {
            let why = "the first two maketrans arguments must have equal length";
            return Err(self.value_err(why));
        }
        for (from, to) in from.iter().zip(&to) {
            let (key, value) = (PyKey::Int(*from as i64), PyVal::Int(*to as i64));
            self.put_key(&table, key, value, None)?;
        }
        if args.get(2).is_some() {
            for c in text_arg(self, args, 2, "maketrans()")?.chars() {
                self.put_key(&table, PyKey::Int(c as i64), PyVal::None, None)?;
            }
        }
        Ok(table)
    }

    fn partition(&mut self, args: &Args, right: bool) -> Res {
        let text = own(args);
        let sep = match self.plain(args.at(1)) {
            PyVal::Str(sep) if sep.is_empty() => return Err(self.value_err("empty separator")),
            PyVal::Str(sep) => sep,
            other => {
                let of = self.type_name(&other);
                return Err(self.type_err(format!("must be str, not {of}")));
            }
        };
        let place = if right {
            text.rfind(&sep)
        } else {
            text.find(&sep)
        };
        let parts = match (place, right) {
            (Some(at), _) => [&text[..at], &sep, &text[at + sep.len()..]],
            (None, false) => [text, "", ""],
            (None, true) => ["", "", text],
        };
        self.new_tuple(parts.map(PyVal::text).to_vec())
    }

    /// Pays for a look at each letter of a text. Those outside of ASCII are looked up in tables.
    fn pay_letters(&mut self, text: &str) -> Res<()> {
        let price = if text.is_ascii() { 128 } else { 64 };
        self.consume_fuel(text.len() as u64 / price)
    }

    /// A text with other letters, as `upper` makes it.
    fn changed_text(&mut self, args: &Args, change: impl Fn(&str) -> String) -> Res {
        let text = own(args);
        self.pay_letters(text)?;
        self.new_text(change(text))
    }

    /// Whether all letters are of a kind, and there is one.
    fn all_letters(&mut self, args: &Args, test: impl Fn(char) -> bool) -> Res {
        let text = own(args);
        self.pay_letters(text)?;
        Ok(PyVal::Bool(!text.is_empty() && text.chars().all(test)))
    }

    /// Runs a method of a text for bytes, of which each is a letter.
    fn as_text(&mut self, name: &str, args: Args, host: Host) -> Res {
        let Some(native) = STR.iter().find(|n| n.name == name) else {
            return Err(self.type_err("bytes do not have this method"));
        };
        let mut pos = Vec::with_capacity(args.pos.len());
        // `b"ab".find(97)`: one byte as a number.
        let by_number = matches!(name, "count" | "find" | "rfind" | "index" | "rindex");
        for (at, value) in args.pos.into_iter().enumerate() {
            pos.push(match (&value, self.heap.of(&value)) {
                (PyVal::Int(n), _) if by_number && at == 1 => match u8::try_from(*n) {
                    Ok(byte) => PyVal::Str(char::from(byte).to_string()),
                    Err(_) => return Err(self.value_err("byte must be in range(0, 256)")),
                },
                (_, Some(HeapObj::Bytes(bytes))) => {
                    PyVal::Str(bytes.iter().map(|b| char::from(*b)).collect())
                }
                (PyVal::Str(_), _) => {
                    return Err(self.type_err("a bytes-like object is required, not 'str'"));
                }
                (PyVal::Tuple(items), _) => {
                    let mut texts = Vec::new();
                    for item in items {
                        let Some(HeapObj::Bytes(bytes)) = self.heap.of(item) else {
                            let of = self.type_name(item);
                            let why = format!("a bytes-like object is required, not '{of}'");
                            return Err(self.type_err(why));
                        };
                        texts.push(PyVal::Str(bytes.iter().map(|b| char::from(*b)).collect()));
                    }
                    PyVal::tuple(texts)
                }
                _ => value,
            });
        }
        let given = pos
            .iter()
            .rposition(|v| !v.is_unbound())
            .map_or(0, |at| at + 1);
        pos.truncate(given);
        let result = self.call_native(native, Args::of(pos), host);
        let result = result.map_err(|error| match error {
            PyError::Runtime {
                kind,
                message,
                frames,
                value,
            } if message == "substring not found" => {
                let message = "subsection not found".to_string();
                PyError::Runtime {
                    kind,
                    message,
                    frames,
                    value,
                }
            }
            error => error,
        });
        self.back_to_bytes(result?)
    }

    fn back_to_bytes(&mut self, value: PyVal) -> Res {
        match value {
            PyVal::Str(text) => {
                let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
                self.new_obj(HeapObj::Bytes(bytes.into()))
            }
            PyVal::Tuple(items) => {
                let mut out = Vec::new();
                for item in items.into_vec() {
                    out.push(self.back_to_bytes(item)?);
                }
                self.new_tuple(out)
            }
            PyVal::Handle(_) => {
                let mut out = Vec::new();
                for item in self.to_vec(&value)? {
                    out.push(self.back_to_bytes(item)?);
                }
                self.new_list(out)
            }
            other => Ok(other),
        }
    }

    fn bytes_of(&self, args: &Args, at: usize) -> Res<Vec<u8>> {
        match self.heap.of(&args.at(at)) {
            Some(HeapObj::Bytes(bytes)) => Ok(bytes.to_vec()),
            _ => {
                let of = self.type_name(&args.at(at));
                Err(self.type_err(format!("a bytes-like object is required, not '{of}'")))
            }
        }
    }

    // Lists

    fn list_pop(&mut self, args: &Args) -> Res {
        let id = id_of(args);
        let at = match args.get(1) {
            Some(at) => self.whole_arg(at)?,
            None => -1,
        };
        let Some(HeapObj::List(items)) = self.heap.get_mut(id) else {
            return Ok(PyVal::None);
        };
        if items.is_empty() {
            return Err(self.runtime_err("IndexError", "pop from empty list"));
        }
        let len = items.len();
        let Some(at) = crate::ops::place_in(at, len) else {
            return Err(self.runtime_err("IndexError", "pop index out of range"));
        };
        let value = items.remove(at);
        self.heap.shrink(value.approx_size());
        self.consume_fuel((len - at) as u64 / 1024)?;
        self.handed(value)
    }

    /// A value that left an object: its bytes are outside of the heap from here on.
    fn handed(&mut self, value: PyVal) -> Res {
        if let PyVal::Str(_) | PyVal::Tuple(_) = value {
            self.count(value.approx_size())?;
        }
        Ok(value)
    }

    fn list_sort(&mut self, args: &Args, mut host: Host) -> Res {
        let id = id_of(args);
        let reverse = match args.get(2) {
            Some(value) => self.truth(value, host.as_deref_mut())?,
            None => false,
        };
        let key = args.get(1).filter(|k| !k.is_none()).cloned();
        let items = match self.heap.get_mut(id) {
            Some(HeapObj::List(items)) => std::mem::take(items),
            _ => return Ok(PyVal::None),
        };
        // They are in no object while they are sorted, and a function of the plugin may run.
        let held = self.stack.len();
        self.stack.push(PyVal::tuple(items.clone()));
        let sorted = self.sort(items, key.as_ref(), reverse, host);
        let before = self.stack.get(held).cloned();
        self.stack.truncate(held);
        let (items, error) = match sorted {
            Ok(items) => (items, None),
            Err(error) => match before {
                Some(PyVal::Tuple(items)) => (items.into_vec(), Some(error)),
                _ => (Vec::new(), Some(error)),
            },
        };
        let mut changed = false;
        if let Some(HeapObj::List(place)) = self.heap.get_mut(id) {
            changed = !place.is_empty();
            *place = items;
        }
        match error {
            Some(error) => Err(error),
            None if changed => Err(self.value_err("list modified during sort")),
            None => Ok(PyVal::None),
        }
    }

    fn index_in_row(&mut self, args: &Args, of: &str, host: Host) -> Res {
        let items = self.to_vec(&args.pos[0])?;
        self.consume_fuel(items.len() as u64 / 16)?;
        let place = match self.bounds(args, 2, items.len())? {
            Some((from, to)) if from <= items.len() => self
                .position(&items[from..to], &args.pos[1], host)?
                .map(|at| at + from),
            _ => None,
        };
        match place {
            Some(at) => Ok(PyVal::Int(at as i64)),
            None => Err(self.value_err(format!("{of}.index(x): x not in {of}"))),
        }
    }

    fn count_in_row(&mut self, args: &Args, mut host: Host) -> Res {
        let items = self.to_vec(&args.pos[0])?;
        self.consume_fuel(items.len() as u64 / 16)?;
        let mut count = 0;
        for item in &items {
            count += i64::from(self.equal(item, &args.pos[1], host.as_deref_mut())?);
        }
        Ok(PyVal::Int(count))
    }

    /// `remove(value)` of a list or deque.
    fn remove_from_row(&mut self, args: &Args, of: &str, host: Host) -> Res {
        let items = self.to_vec(&args.pos[0])?;
        self.consume_fuel(items.len() as u64 / 16)?;
        let Some(at) = self.position(&items, &args.pos[1], host)? else {
            return Err(self.value_err(format!("{of}.remove(x): x not in {of}")));
        };
        let gone = match self.heap.get_mut(id_of(args)) {
            Some(HeapObj::List(items)) if at < items.len() => Some(items.remove(at)),
            Some(HeapObj::Deque { items, .. }) => items.remove(at),
            _ => None,
        };
        self.heap.shrink(gone.map_or(0, |v| v.approx_size()));
        Ok(PyVal::None)
    }

    fn insert_in_row(&mut self, args: &Args) -> Res {
        let id = id_of(args);
        let len = self.len_of(&args.pos[0], None)?;
        self.may_have(len + 1)?;
        let at = self.whole_arg(&args.pos[1])?;
        let at = if at < 0 {
            at.saturating_add(len as i64).max(0)
        } else {
            at
        };
        let at = (at as usize).min(len);
        let value = args.pos[2].clone();
        self.grow(value.approx_size())?;
        match self.heap.get_mut(id) {
            Some(HeapObj::List(items)) => items.insert(at, value),
            Some(HeapObj::Deque { items, most, .. }) => {
                if most.is_some_and(|most| items.len() >= most) {
                    let why = "deque already at its maximum size";
                    return Err(self.runtime_err("IndexError", why));
                }
                items.insert(at, value);
            }
            _ => {}
        }
        self.consume_fuel((len - at) as u64 / 1024)?;
        Ok(PyVal::None)
    }

    fn reverse_row(&mut self, args: &Args) -> Res {
        let len = match self.heap.get_mut(id_of(args)) {
            Some(HeapObj::List(items)) => {
                items.reverse();
                items.len()
            }
            Some(HeapObj::Deque { items, .. }) => {
                items.make_contiguous().reverse();
                items.len()
            }
            _ => 0,
        };
        self.consume_fuel(len as u64 / 64)?;
        Ok(PyVal::None)
    }

    /// Makes a list, dict, set or deque empty.
    fn clear(&mut self, args: &Args) -> Res {
        let Some(obj) = self.heap.get_mut(id_of(args)) else {
            return Ok(PyVal::None);
        };
        let before = obj.approx_size();
        match obj {
            HeapObj::List(items) => *items = Vec::new(),
            HeapObj::Dict(entries) => *entries = Vec::new(),
            HeapObj::Set(keys) => *keys = Vec::new(),
            HeapObj::Deque { items, .. } => items.clear(),
            _ => {}
        }
        let after = obj.approx_size();
        self.heap.shrink(before.saturating_sub(after));
        Ok(PyVal::None)
    }

    fn deque_push(&mut self, args: &Args, left: bool) -> Res {
        let value = args.pos[1].clone();
        self.grow(value.approx_size())?;
        let mut gone = None;
        if let Some(HeapObj::Deque { items, most, .. }) = self.heap.get_mut(id_of(args)) {
            match left {
                true => items.push_front(value),
                false => items.push_back(value),
            }
            if most.is_some_and(|most| items.len() > most) {
                gone = if left {
                    items.pop_back()
                } else {
                    items.pop_front()
                };
            }
            let len = items.len();
            self.may_have(len)?;
        }
        self.heap.shrink(gone.map_or(0, |v| v.approx_size()));
        Ok(PyVal::None)
    }

    fn deque_pop(&mut self, args: &Args, left: bool) -> Res {
        let value = match self.heap.get_mut(id_of(args)) {
            Some(HeapObj::Deque { items, .. }) if left => items.pop_front(),
            Some(HeapObj::Deque { items, .. }) => items.pop_back(),
            _ => None,
        };
        match value {
            Some(value) => {
                self.heap.shrink(value.approx_size());
                self.handed(value)
            }
            None => Err(self.runtime_err("IndexError", "pop from an empty deque")),
        }
    }

    // Dicts

    fn dict_view(&mut self, args: &Args, what: View) -> Res {
        let dict = id_of(args);
        self.new_obj(HeapObj::View { dict, what })
    }

    fn value_at(&self, dict: ObjId, at: usize) -> PyVal {
        match self.heap.get(dict) {
            Some(HeapObj::Dict(entries)) => entries.get(at).map_or(PyVal::None, |e| e.1.clone()),
            _ => PyVal::None,
        }
    }

    /// `get`, and `setdefault` if `put`.
    fn dict_get(&mut self, args: &Args, put: bool, mut host: Host) -> Res {
        let id = id_of(args);
        let key = self.dict_key(&args.pos[1], host.as_deref_mut())?;
        if let Some(at) = self.place_of(id, &key, host.as_deref_mut())? {
            return Ok(self.value_at(id, at));
        }
        let other = args.at(2);
        if put {
            self.put_key(&args.pos[0], key, other.clone(), host)?;
        }
        Ok(other)
    }

    fn dict_pop(&mut self, args: &Args, mut host: Host) -> Res {
        let key = self.dict_key(&args.pos[1], host.as_deref_mut())?;
        match (self.take_key(id_of(args), &key, host)?, args.get(2)) {
            (Some(value), _) => self.handed(value),
            (None, Some(other)) => Ok(other.clone()),
            _ => Err(self.err_with("KeyError", vec![args.pos[1].clone()])),
        }
    }

    // Sets

    /// Takes a member out; `false`: it was not there.
    fn take_member(&mut self, set: ObjId, key: &PyKey, host: Host) -> Res<bool> {
        let keys = match self.heap.get(set) {
            Some(HeapObj::Set(keys)) => match key.place_in(keys.iter()) {
                Some(place) => {
                    let len = keys.len();
                    self.pay_lookups(1, len)?;
                    return Ok(self.drop_member(set, place));
                }
                None => keys.clone(),
            },
            _ => return Ok(false),
        };
        self.pay_lookups(1, keys.len())?;
        let place = self.find_key(&keys, key, host)?;
        Ok(self.drop_member(set, place))
    }

    fn drop_member(&mut self, set: ObjId, place: Option<usize>) -> bool {
        let (Some(at), Some(HeapObj::Set(keys))) = (place, self.heap.get_mut(set)) else {
            return false;
        };
        if at >= keys.len() {
            return false;
        }
        let gone = keys.remove(at).approx_size();
        self.heap.shrink(gone);
        true
    }

    /// `union`, `intersection`, `difference` with any number of others.
    fn set_with(&mut self, args: &Args, op: BinOp, mut host: Host) -> Res<Vec<PyKey>> {
        let mut keys = self.keys_of(&args.pos[0]).unwrap_or_default();
        for other in &args.pos[1..] {
            let other = self.collect_keys(other, host.as_deref_mut())?;
            keys = self.combine(op, keys, other, host.as_deref_mut())?;
        }
        Ok(keys)
    }

    fn new_set(&mut self, args: &Args, keys: Vec<PyKey>) -> Res {
        let frozen = self.kind_of(&args.pos[0]) == Kind::FrozenSet;
        self.new_obj(match frozen {
            true => HeapObj::FrozenSet(Keys::members(keys)),
            false => HeapObj::Set(keys),
        })
    }

    /// Whether all of the one are in the other, or none if `none`.
    fn set_test(&mut self, a: &PyVal, b: &PyVal, none: bool, mut host: Host) -> Res {
        let a = self.collect_keys(a, host.as_deref_mut())?;
        let b = self.collect_keys(b, host.as_deref_mut())?;
        let op = if none { BinOp::BitAnd } else { BinOp::Sub };
        Ok(PyVal::Bool(self.combine(op, a, b, host)?.is_empty()))
    }

    // Numbers

    fn big_arg(&self, value: &PyVal) -> BigInt {
        self.num(value)
            .as_ref()
            .and_then(Num::big)
            .unwrap_or_default()
    }

    fn int_to_bytes(&mut self, args: &Args) -> Res {
        let n = self.big_arg(&args.pos[0]);
        let len = args.get(1).map_or(Ok(1), |n| self.whole_arg(n))?;
        let Ok(len) = usize::try_from(len) else {
            return Err(self.value_err("length argument must be non-negative"));
        };
        if len > MAX_STR_LEN {
            return Err(self.too_long(len));
        }
        let little = self.byte_order(args.get(2))?;
        let signed = args.get(3).is_some_and(|v| self.is_truthy(v));
        if n.is_negative() && !signed {
            let why = "can't convert negative int to unsigned";
            return Err(self.runtime_err("OverflowError", why));
        }
        let bits = if n.is_negative() {
            n.add(&BigInt::from_i64(1)).bits()
        } else {
            n.bits()
        };
        if bits + u64::from(signed) > len as u64 * 8 && !(len == 0 && n.is_zero()) {
            return Err(self.runtime_err("OverflowError", "int too big to convert"));
        }
        let n = match n.is_negative() {
            true => n.add(&BigInt::from_i64(1).shl(len as u64 * 8)),
            false => n,
        };
        let mut bytes = Vec::with_capacity(len);
        if len > 0 {
            let hex = n.digits(16);
            let hex = "0".repeat((len * 2).saturating_sub(hex.len())) + &hex;
            for pair in hex.as_bytes().chunks(2) {
                let pair = std::str::from_utf8(pair).unwrap_or("0");
                bytes.push(u8::from_str_radix(pair, 16).unwrap_or(0));
            }
        }
        if little {
            bytes.reverse();
        }
        self.new_obj(HeapObj::Bytes(bytes.into()))
    }

    /// Whether the order is `little`.
    fn byte_order(&self, value: Option<&PyVal>) -> Res<bool> {
        match value.map(|v| v.as_str()) {
            None | Some(Some("big")) => Ok(false),
            Some(Some("little")) => Ok(true),
            _ => Err(self.value_err("byteorder must be either 'little' or 'big'")),
        }
    }

    fn int_from_bytes(&mut self, args: &Args, host: Host) -> Res {
        let bytes = match self.bytes_of(args, 0) {
            Ok(bytes) => bytes,
            Err(_) => {
                let id = self.kind_id(Kind::Bytes);
                let made = self.make_native(id, Args::of(vec![args.at(0)]), host)?;
                self.bytes_of(&Args::of(vec![made]), 0)?
            }
        };
        let mut bytes = bytes;
        if self.byte_order(args.get(1))? {
            bytes.reverse();
        }
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let n = BigInt::parse(&hex, 16).unwrap_or_default();
        let signed = args.get(2).is_some_and(|v| self.is_truthy(v));
        let n = match signed && bytes.first().is_some_and(|b| *b >= 0x80) {
            true => n.sub(&BigInt::from_i64(1).shl(bytes.len() as u64 * 8)),
            false => n,
        };
        self.new_int(n)
    }

    fn ratio(&mut self, x: f64) -> Res {
        if !x.is_finite() {
            let (kind, what) = match x.is_nan() {
                true => ("ValueError", "NaN"),
                false => ("OverflowError", "Infinity"),
            };
            let why = format!("cannot convert {what} to integer ratio");
            return Err(self.runtime_err(kind, why));
        }
        let (mut top, mut down) = (x, 0u64);
        while top.fract() != 0.0 {
            top *= 2.0;
            down += 1;
        }
        let top = BigInt::from_f64(top).unwrap_or_default();
        let top = self.new_int(top)?;
        let down = self.new_int(BigInt::from_i64(1).shl(down))?;
        self.new_tuple(vec![top, down])
    }

    // Comparisons and operators under their names

    fn named_op(&mut self, args: &Args, op: BinOp, turned: bool, host: Host) -> Res {
        let (a, b) = (self.plain(args.at(0)), self.plain(args.at(1)));
        let (a, b) = if turned { (b, a) } else { (a, b) };
        let done = self.native_binary(op, a, &b, host)?;
        Ok(done.unwrap_or_else(|| self.not_implemented.clone()))
    }

    fn named_compare(&mut self, args: &Args, op: CmpOp, host: Host) -> Res {
        let (a, b) = (self.plain(args.at(0)), self.plain(args.at(1)));
        let group = |vm: &Self, v: &PyVal| match vm.kind_of(v) {
            Kind::Bool | Kind::Int | Kind::Float => Kind::Int,
            Kind::Set | Kind::FrozenSet | Kind::Keys | Kind::Items => Kind::Set,
            kind => kind,
        };
        let kind = group(self, &a);
        let ordered = !matches!(op, CmpOp::Eq | CmpOp::NotEq);
        if kind != group(self, &b) || ordered && kind == Kind::Dict {
            return Ok(self.not_implemented.clone());
        }
        self.compare(op, &a, &b, host)
    }

    fn property_with(&mut self, args: &Args, at: usize) -> Res {
        let Some(HeapObj::Property(parts)) = self.heap.of(&args.pos[0]) else {
            return Ok(PyVal::None);
        };
        let mut parts = parts.clone();
        parts[at] = args.pos[1].clone();
        self.new_obj(HeapObj::Property(parts))
    }

    fn generator_step(&mut self, step: Res<Result<PyVal, PyVal>>) -> Res {
        match step? {
            Ok(value) => Ok(value),
            Err(value) => Err(self.stop(value)),
        }
    }

    /// The error that `generator.throw` was given.
    fn thrown(&mut self, args: &Args, host: Host) -> Res<PyError> {
        let mut value = args.at(1);
        if matches!(self.heap.of(&value), Some(HeapObj::Class(_))) {
            let given: Vec<PyVal> = args
                .get(2)
                .filter(|v| !v.is_none())
                .cloned()
                .into_iter()
                .collect();
            value = self.call(&value, Args::of(given), host)?;
        }
        if self.exc(&value).is_none() {
            let of = self.type_name(&value);
            let why = format!(
                "exceptions must be classes or instances deriving from BaseException, not {of}"
            );
            return Err(self.type_err(why));
        }
        Ok(self.error_of(&value))
    }

    fn subclasses(&mut self, of: ObjId) -> Res {
        let all = self.heap.all();
        self.consume_fuel(all.len() as u64 / 16)?;
        let direct = all.into_iter().filter(
            |value| matches!(self.heap.of(value), Some(HeapObj::Class(c)) if c.bases.contains(&of)),
        );
        let direct = direct.collect();
        self.new_list(direct)
    }
}

const NO: &[&str] = &[];

static STR: &[Native] = &[
    method(Kind::Str, "capitalize", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, |text| {
            let mut out = String::with_capacity(text.len());
            let mut small = text::Small::of(text);
            for (at, c) in text.char_indices() {
                small.letter(c, at > 0, &mut out);
            }
            out
        })
    }),
    method(Kind::Str, "casefold", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, |text| {
            let mut out = String::with_capacity(text.len());
            text.chars().for_each(|c| text::fold_letter(c, &mut out));
            out
        })
    }),
    method(Kind::Str, "center", 1, 2, NO, |vm, a, _| vm.pad_text(&a, 2)),
    method(Kind::Str, "ljust", 1, 2, NO, |vm, a, _| vm.pad_text(&a, 0)),
    method(Kind::Str, "rjust", 1, 2, NO, |vm, a, _| vm.pad_text(&a, 1)),
    method(Kind::Str, "count", 1, 3, NO, |vm, a, _| {
        let part = text_arg(vm, &a, 1, "count()")?;
        let text = own(&a);
        vm.consume_fuel(text.len() as u64 / 256)?;
        let Some((from, to)) = vm.bounds(&a, 2, letters(text))? else {
            return Ok(PyVal::Int(0));
        };
        let inside = cut(text, from, to);
        let count = match part.is_empty() {
            true => letters(inside) + 1,
            false => inside.matches(part.as_str()).count(),
        };
        Ok(PyVal::Int(count as i64))
    }),
    method(
        Kind::Str,
        "encode",
        0,
        2,
        &["encoding", "errors"],
        |vm, a, _| {
            let name = a.get(1).map_or("utf-8".to_string(), |v| vm.val_to_str(v));
            let errors = a.get(2).map_or("strict".to_string(), |v| vm.val_to_str(v));
            vm.encode(own(&a), &name, &errors)
        },
    ),
    method(Kind::Str, "endswith", 1, 3, NO, |vm, a, _| {
        vm.begins(&a, true)
    }),
    method(Kind::Str, "startswith", 1, 3, NO, |vm, a, _| {
        vm.begins(&a, false)
    }),
    method(Kind::Str, "expandtabs", 0, 1, &["tabsize"], |vm, a, _| {
        let size = a.get(1).map_or(Ok(8), |n| vm.whole_arg(n))?;
        let size = usize::try_from(size).unwrap_or(0);
        let mut out = String::new();
        let mut column = 0;
        for c in own(&a).chars() {
            match c {
                '\t' if size == 0 => {}
                '\t' => {
                    let more = size - column % size;
                    if out.len().saturating_add(more) > MAX_STR_LEN {
                        return Err(vm.too_long(more));
                    }
                    out.extend(std::iter::repeat_n(' ', more));
                    column += more;
                }
                '\n' | '\r' => {
                    out.push(c);
                    column = 0;
                }
                c => {
                    out.push(c);
                    column += 1;
                }
            }
        }
        vm.consume_fuel(out.len() as u64 / 256)?;
        vm.new_text(out)
    }),
    method(Kind::Str, "find", 1, 3, NO, |vm, a, _| {
        let place = vm.find_text(&a, "find", false)?;
        Ok(PyVal::Int(place.map_or(-1, |at| at as i64)))
    }),
    method(Kind::Str, "rfind", 1, 3, NO, |vm, a, _| {
        let place = vm.find_text(&a, "rfind", true)?;
        Ok(PyVal::Int(place.map_or(-1, |at| at as i64)))
    }),
    method(Kind::Str, "index", 1, 3, NO, |vm, a, _| {
        match vm.find_text(&a, "index", false)? {
            Some(at) => Ok(PyVal::Int(at as i64)),
            None => Err(vm.value_err("substring not found")),
        }
    }),
    method(Kind::Str, "rindex", 1, 3, NO, |vm, a, _| {
        match vm.find_text(&a, "rindex", true)? {
            Some(at) => Ok(PyVal::Int(at as i64)),
            None => Err(vm.value_err("substring not found")),
        }
    }),
    method(Kind::Str, "format", 0, ANY, NAMES, |vm, mut a, host| {
        let text = a.pos.remove(0);
        vm.str_format(text.as_str().unwrap_or(""), &a, None, host)
    }),
    method(Kind::Str, "format_map", 1, 1, NO, |vm, a, host| {
        vm.str_format(own(&a), &Args::default(), Some(&a.pos[1]), host)
    }),
    method(Kind::Str, "isalnum", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, |c| text::is_letter(c) || text::is_number(c))
    }),
    method(Kind::Str, "isalpha", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, text::is_letter)
    }),
    method(Kind::Str, "isascii", 0, 0, NO, |_, a, _| {
        Ok(PyVal::Bool(own(&a).is_ascii()))
    }),
    method(Kind::Str, "isdecimal", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, |c| text::digit(c).is_some())
    }),
    method(Kind::Str, "isdigit", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, text::is_digit)
    }),
    method(Kind::Str, "isnumeric", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, text::is_number)
    }),
    method(Kind::Str, "isidentifier", 0, 0, NO, |vm, a, _| {
        vm.pay_letters(own(&a))?;
        let mut letters = own(&a).chars();
        let first = letters.next().is_some_and(|c| text::is_in_name(c, true));
        let fine = first && letters.all(|c| text::is_in_name(c, false));
        Ok(PyVal::Bool(fine))
    }),
    method(Kind::Str, "islower", 0, 0, NO, |vm, a, _| {
        vm.pay_letters(own(&a))?;
        let other = |c: char| c.is_uppercase() || text::is_title_letter(c);
        Ok(PyVal::Bool(text::all_cased(own(&a), other)))
    }),
    method(Kind::Str, "isupper", 0, 0, NO, |vm, a, _| {
        vm.pay_letters(own(&a))?;
        let other = |c: char| c.is_lowercase() || text::is_title_letter(c);
        Ok(PyVal::Bool(text::all_cased(own(&a), other)))
    }),
    method(Kind::Str, "isprintable", 0, 0, NO, |vm, a, _| {
        vm.pay_letters(own(&a))?;
        Ok(PyVal::Bool(own(&a).chars().all(text::is_printable)))
    }),
    method(Kind::Str, "isspace", 0, 0, NO, |vm, a, _| {
        vm.all_letters(&a, is_space)
    }),
    method(Kind::Str, "istitle", 0, 0, NO, |vm, a, _| {
        vm.pay_letters(own(&a))?;
        Ok(PyVal::Bool(text::is_title(own(&a))))
    }),
    method(Kind::Str, "join", 1, 1, NO, |vm, a, host| vm.join(&a, host)),
    method(Kind::Str, "lower", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, str::to_lowercase)
    }),
    method(Kind::Str, "upper", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, str::to_uppercase)
    }),
    method(Kind::Str, "swapcase", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, |text| {
            let mut out = String::with_capacity(text.len());
            let mut small = text::Small::of(text);
            for c in text.chars() {
                match (c.is_uppercase(), c.is_lowercase()) {
                    (true, _) => small.letter(c, true, &mut out),
                    (_, true) => out.extend(c.to_uppercase()),
                    _ => out.push(c),
                }
            }
            out
        })
    }),
    method(Kind::Str, "title", 0, 0, NO, |vm, a, _| {
        vm.changed_text(&a, text::title)
    }),
    method(Kind::Str, "strip", 0, 1, NO, |vm, a, _| {
        vm.strip(&a, "strip", true, true)
    }),
    method(Kind::Str, "lstrip", 0, 1, NO, |vm, a, _| {
        vm.strip(&a, "lstrip", true, false)
    }),
    method(Kind::Str, "rstrip", 0, 1, NO, |vm, a, _| {
        vm.strip(&a, "rstrip", false, true)
    }),
    func("maketrans", 1, 3, NO, |vm, a, _| vm.make_trans(&a)),
    method(Kind::Str, "translate", 1, 1, NO, |vm, a, host| {
        vm.translate(&a, host)
    }),
    method(Kind::Str, "partition", 1, 1, NO, |vm, a, _| {
        vm.partition(&a, false)
    }),
    method(Kind::Str, "rpartition", 1, 1, NO, |vm, a, _| {
        vm.partition(&a, true)
    }),
    method(Kind::Str, "removeprefix", 1, 1, NO, |vm, a, _| {
        let part = text_arg(vm, &a, 1, "removeprefix()")?;
        vm.new_text(
            own(&a)
                .strip_prefix(part.as_str())
                .unwrap_or(own(&a))
                .to_string(),
        )
    }),
    method(Kind::Str, "removesuffix", 1, 1, NO, |vm, a, _| {
        let part = text_arg(vm, &a, 1, "removesuffix()")?;
        vm.new_text(
            own(&a)
                .strip_suffix(part.as_str())
                .unwrap_or(own(&a))
                .to_string(),
        )
    }),
    method(
        Kind::Str,
        "replace",
        2,
        3,
        &["", "", "count"],
        |vm, a, _| vm.replace_text(&a),
    ),
    method(
        Kind::Str,
        "split",
        0,
        2,
        &["sep", "maxsplit"],
        |vm, a, _| vm.split_text(&a, false),
    ),
    method(
        Kind::Str,
        "rsplit",
        0,
        2,
        &["sep", "maxsplit"],
        |vm, a, _| vm.split_text(&a, true),
    ),
    method(Kind::Str, "splitlines", 0, 1, &["keepends"], |vm, a, _| {
        let keep = a.get(1).is_some_and(|v| vm.is_truthy(v));
        vm.texts(text::lines(own(&a), keep))
    }),
    method(Kind::Str, "zfill", 1, 1, NO, |vm, a, _| {
        let width = usize::try_from(vm.whole_arg(&a.pos[1])?).unwrap_or(0);
        let text = own(&a);
        let missing = width.saturating_sub(letters(text));
        if missing > MAX_STR_LEN {
            return Err(vm.too_long(missing));
        }
        let signed = text.starts_with(['+', '-']);
        let (sign, digits) = text.split_at(usize::from(signed));
        vm.new_text(format!("{sign}{}{digits}", "0".repeat(missing)))
    }),
    method(Kind::Str, "__str__", 0, 0, NO, |_, a, _| Ok(a.at(0))),
];

macro_rules! by_text {
    ($($name:literal $least:literal $most:literal),* $(,)?) => {
        &[$(method(Kind::Bytes, $name, $least, $most, NO, |vm, a, host| vm.as_text($name, a, host))),*]
    };
}

static BYTES_BY_TEXT: &[Native] = by_text![
    "center" 1 2, "ljust" 1 2, "rjust" 1 2, "count" 1 3, "endswith" 1 3, "startswith" 1 3,
    "expandtabs" 0 1, "find" 1 3, "rfind" 1 3, "index" 1 3, "rindex" 1 3, "strip" 0 1,
    "lstrip" 0 1, "rstrip" 0 1, "partition" 1 1, "rpartition" 1 1, "removeprefix" 1 1,
    "removesuffix" 1 1, "replace" 2 3, "split" 0 2, "rsplit" 0 2, "splitlines" 0 1, "zfill" 1 1,
];

macro_rules! ascii_only {
    ($($name:literal $change:expr),* $(,)?) => {
        &[$(method(Kind::Bytes, $name, 0, 0, NO, |vm, a, _| {
            let change: fn(&[u8]) -> Vec<u8> = $change;
            let bytes = change(&vm.bytes_of(&a, 0)?);
            vm.new_obj(HeapObj::Bytes(bytes.into()))
        })),*]
    };
}

static BYTES_CASES: &[Native] = ascii_only![
    "upper" | b | b.to_ascii_uppercase(),
    "lower" | b | b.to_ascii_lowercase(),
];

static BYTES: &[Native] = &[
    method(
        Kind::Bytes,
        "decode",
        0,
        2,
        &["encoding", "errors"],
        |vm, a, _| {
            let bytes = vm.bytes_of(&a, 0)?;
            let name = a.get(1).map_or("utf-8".to_string(), |v| vm.val_to_str(v));
            let errors = a.get(2).map_or("strict".to_string(), |v| vm.val_to_str(v));
            vm.decode(&bytes, &name, &errors)
        },
    ),
    method(Kind::Bytes, "hex", 0, 1, &["sep"], |vm, a, _| {
        let sep = a.get(1).map_or(String::new(), |v| vm.val_to_str(v));
        let bytes = vm.bytes_of(&a, 0)?;
        if bytes.len() * (2 + sep.len()) > MAX_STR_LEN {
            return Err(vm.too_long(bytes.len() * 2));
        }
        let parts: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
        vm.new_text(parts.join(&sep))
    }),
    func("fromhex", 1, 1, NO, |vm, a, _| {
        let text = text_arg(vm, &a, 0, "fromhex()")?;
        let digits: Vec<(usize, char)> = text
            .chars()
            .enumerate()
            .filter(|(_, c)| !c.is_ascii_whitespace())
            .collect();
        let mut bytes = Vec::with_capacity(digits.len() / 2);
        for pair in digits.chunks(2) {
            let value = |n: usize| pair.get(n).and_then(|(_, c)| c.to_digit(16));
            match (value(0), value(1)) {
                (Some(a), Some(b)) => bytes.push((a * 16 + b) as u8),
                (first, _) => {
                    let at = pair[usize::from(first.is_some() && pair.len() > 1)].0;
                    let why = match pair.len() {
                        1 if first.is_some() => {
                            "fromhex() arg must contain an even number of hexadecimal digits"
                                .to_string()
                        }
                        _ => format!(
                            "non-hexadecimal number found in fromhex() arg at position {at}"
                        ),
                    };
                    return Err(vm.value_err(why));
                }
            }
        }
        vm.new_obj(HeapObj::Bytes(bytes.into()))
    }),
    method(Kind::Bytes, "join", 1, 1, NO, |vm, a, host| {
        let mut all = Vec::new();
        for (at, item) in vm.collect_items(&a.pos[1], host)?.into_iter().enumerate() {
            let Some(HeapObj::Bytes(_)) = vm.heap.of(&item) else {
                let of = vm.type_name(&item);
                let why = format!("sequence item {at}: expected a bytes-like object, {of} found");
                return Err(vm.type_err(why));
            };
            all.push(vm.bytes_of(&Args::of(vec![item]), 0)?);
        }
        let sep = vm.bytes_of(&a, 0)?;
        let bytes: usize = all.iter().map(|b| b.len() + sep.len()).sum();
        if bytes > MAX_STR_LEN {
            return Err(vm.too_long(bytes));
        }
        vm.new_obj(HeapObj::Bytes(all.join(&sep[..]).into()))
    }),
    method(Kind::Bytes, "isdigit", 0, 0, NO, |vm, a, _| {
        let bytes = vm.bytes_of(&a, 0)?;
        Ok(PyVal::Bool(
            !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit),
        ))
    }),
    method(Kind::Bytes, "isalpha", 0, 0, NO, |vm, a, _| {
        let bytes = vm.bytes_of(&a, 0)?;
        Ok(PyVal::Bool(
            !bytes.is_empty() && bytes.iter().all(u8::is_ascii_alphabetic),
        ))
    }),
    method(Kind::Bytes, "isalnum", 0, 0, NO, |vm, a, _| {
        let bytes = vm.bytes_of(&a, 0)?;
        Ok(PyVal::Bool(
            !bytes.is_empty() && bytes.iter().all(u8::is_ascii_alphanumeric),
        ))
    }),
    method(Kind::Bytes, "isspace", 0, 0, NO, |vm, a, _| {
        let bytes = vm.bytes_of(&a, 0)?;
        let space = |b: &u8| matches!(b, b' ' | 9..=13);
        Ok(PyVal::Bool(!bytes.is_empty() && bytes.iter().all(space)))
    }),
];

static LIST: &[Native] = &[
    method(Kind::List, "append", 1, 1, NO, |vm, mut a, _| {
        let value = a.pos.pop().unwrap_or(PyVal::None);
        vm.append(id_of(&a), value)?;
        Ok(PyVal::None)
    }),
    method(Kind::List, "clear", 0, 0, NO, |vm, a, _| vm.clear(&a)),
    method(Kind::List, "copy", 0, 0, NO, |vm, a, _| {
        let items = vm.to_vec(&a.pos[0])?;
        vm.consume_fuel(items.len() as u64 / 16)?;
        vm.new_list(items)
    }),
    method(Kind::List, "count", 1, 1, NO, |vm, a, host| {
        vm.count_in_row(&a, host)
    }),
    method(Kind::List, "extend", 1, 1, NO, |vm, a, host| {
        vm.extend(id_of(&a), &a.pos[1], host)?;
        Ok(PyVal::None)
    }),
    method(Kind::List, "index", 1, 3, NO, |vm, a, host| {
        vm.index_in_row(&a, "list", host)
    }),
    method(Kind::List, "insert", 2, 2, NO, |vm, a, _| {
        vm.insert_in_row(&a)
    }),
    method(Kind::List, "pop", 0, 1, NO, |vm, a, _| vm.list_pop(&a)),
    method(Kind::List, "remove", 1, 1, NO, |vm, a, host| {
        vm.remove_from_row(&a, "list", host)
    }),
    method(Kind::List, "reverse", 0, 0, NO, |vm, a, _| {
        vm.reverse_row(&a)
    }),
    method(
        Kind::List,
        "sort",
        0,
        0,
        &["key", "reverse"],
        |vm, a, host| vm.list_sort(&a, host),
    ),
    method(Kind::List, "__init__", 0, 1, NO, |vm, a, host| {
        let items = match a.get(1) {
            Some(from) => vm.collect_items(from, host)?,
            None => Vec::new(),
        };
        vm.put_items(id_of(&a), items)?;
        Ok(PyVal::None)
    }),
];

static TUPLE: &[Native] = &[
    method(Kind::Tuple, "count", 1, 1, NO, |vm, a, host| {
        vm.count_in_row(&a, host)
    }),
    method(Kind::Tuple, "index", 1, 3, NO, |vm, a, host| {
        vm.index_in_row(&a, "tuple", host)
    }),
];

static RANGE: &[Native] = &[
    method(Kind::Range, "count", 1, 1, NO, |vm, a, host| {
        vm.contains(&a.pos[0], &a.pos[1], host)
            .map(|there| PyVal::Int(there.into()))
    }),
    method(Kind::Range, "index", 1, 1, NO, |vm, a, host| {
        let there = vm.contains(&a.pos[0], &a.pos[1], host)?;
        match (vm.heap.of(&a.pos[0]), vm.num(&a.pos[1])) {
            (Some(HeapObj::Range { start, step, .. }), Some(n)) if there => {
                let n = n.float().map_or(0, |x| x as i64);
                Ok(PyVal::Int((n - start) / step))
            }
            _ => {
                let shown = vm.val_to_repr(&a.pos[1]);
                Err(vm.value_err(format!("{shown} is not in range")))
            }
        }
    }),
];

static DEQUE: &[Native] = &[
    method(Kind::Deque, "append", 1, 1, NO, |vm, a, _| {
        vm.deque_push(&a, false)
    }),
    method(Kind::Deque, "appendleft", 1, 1, NO, |vm, a, _| {
        vm.deque_push(&a, true)
    }),
    method(Kind::Deque, "clear", 0, 0, NO, |vm, a, _| vm.clear(&a)),
    method(Kind::Deque, "copy", 0, 0, NO, |vm, a, _| {
        let items = vm.to_vec(&a.pos[0])?;
        let most = match vm.heap.of(&a.pos[0]) {
            Some(HeapObj::Deque { most, .. }) => *most,
            _ => None,
        };
        vm.new_deque(items, most)
    }),
    method(Kind::Deque, "count", 1, 1, NO, |vm, a, host| {
        vm.count_in_row(&a, host)
    }),
    method(Kind::Deque, "extend", 1, 1, NO, |vm, a, host| {
        vm.extend(id_of(&a), &a.pos[1], host)?;
        Ok(PyVal::None)
    }),
    method(Kind::Deque, "extendleft", 1, 1, NO, |vm, a, host| {
        for item in vm.collect_items(&a.pos[1], host)? {
            vm.deque_push(&Args::of(vec![a.at(0), item]), true)?;
        }
        Ok(PyVal::None)
    }),
    method(Kind::Deque, "index", 1, 3, NO, |vm, a, host| {
        vm.index_in_row(&a, "deque", host)
    }),
    method(Kind::Deque, "insert", 2, 2, NO, |vm, a, _| {
        vm.insert_in_row(&a)
    }),
    method(Kind::Deque, "pop", 0, 0, NO, |vm, a, _| {
        vm.deque_pop(&a, false)
    }),
    method(Kind::Deque, "popleft", 0, 0, NO, |vm, a, _| {
        vm.deque_pop(&a, true)
    }),
    method(Kind::Deque, "remove", 1, 1, NO, |vm, a, host| {
        vm.remove_from_row(&a, "deque", host)
    }),
    method(Kind::Deque, "reverse", 0, 0, NO, |vm, a, _| {
        vm.reverse_row(&a)
    }),
    method(Kind::Deque, "rotate", 0, 1, NO, |vm, a, _| {
        let by = a.get(1).map_or(Ok(1), |n| vm.whole_arg(n))?;
        let len = match vm.heap.get_mut(id_of(&a)) {
            Some(HeapObj::Deque { items, .. }) if !items.is_empty() => {
                let len = items.len();
                items.rotate_right(by.rem_euclid(len as i64) as usize);
                len
            }
            _ => 0,
        };
        vm.consume_fuel(len as u64 / 64)?;
        Ok(PyVal::None)
    }),
    method(
        Kind::Deque,
        "__init__",
        0,
        2,
        &["iterable", "maxlen"],
        |vm, a, host| {
            let object = a.at(0);
            let args = a.pos[1..]
                .iter()
                .filter(|v| !v.is_unbound())
                .cloned()
                .collect();
            vm.fill_inner(&object, Args::of(args), host)?;
            Ok(PyVal::None)
        },
    ),
];

static DICT: &[Native] = &[
    method(Kind::Dict, "clear", 0, 0, NO, |vm, a, _| vm.clear(&a)),
    method(Kind::Dict, "copy", 0, 0, NO, |vm, a, _| {
        let entries = match vm.heap.of(&a.pos[0]) {
            Some(HeapObj::Dict(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        vm.consume_fuel(entries.len() as u64 / 16)?;
        vm.new_dict(entries)
    }),
    func("fromkeys", 1, 2, NO, |vm, a, mut host| {
        let dict = vm.new_dict(Vec::new())?;
        for key in vm.collect_items(&a.pos[0], host.as_deref_mut())? {
            let key = vm.dict_key(&key, host.as_deref_mut())?;
            vm.put_key(&dict, key, a.at(1), host.as_deref_mut())?;
        }
        Ok(dict)
    }),
    method(Kind::Dict, "get", 1, 2, NO, |vm, a, host| {
        vm.dict_get(&a, false, host)
    }),
    method(Kind::Dict, "setdefault", 1, 2, NO, |vm, a, host| {
        vm.dict_get(&a, true, host)
    }),
    method(Kind::Dict, "items", 0, 0, NO, |vm, a, _| {
        vm.dict_view(&a, View::Items)
    }),
    method(Kind::Dict, "keys", 0, 0, NO, |vm, a, _| {
        vm.dict_view(&a, View::Keys)
    }),
    method(Kind::Dict, "values", 0, 0, NO, |vm, a, _| {
        vm.dict_view(&a, View::Values)
    }),
    method(Kind::Dict, "pop", 1, 2, NO, |vm, a, host| {
        vm.dict_pop(&a, host)
    }),
    method(Kind::Dict, "popitem", 0, 0, NO, |vm, a, _| {
        let last = match vm.heap.get_mut(id_of(&a)) {
            Some(HeapObj::Dict(entries)) => entries.pop(),
            _ => None,
        };
        match last {
            Some((key, value)) => {
                vm.heap.shrink(key.approx_size() + value.approx_size());
                vm.new_tuple(vec![key.to_val(), value])
            }
            None => {
                let why = PyVal::text("popitem(): dictionary is empty");
                Err(vm.err_with("KeyError", vec![why]))
            }
        }
    }),
    method(Kind::Dict, "update", 0, 1, NAMES, |vm, a, host| {
        vm.dict_update(a, host)
    }),
    method(Kind::Dict, "__init__", 0, 1, NAMES, |vm, a, host| {
        vm.dict_update(a, host)
    }),
];

impl PyVm {
    fn dict_update(&mut self, args: Args, mut host: Host) -> Res {
        if let Some(from) = args.get(1) {
            self.merge(&args.pos[0], from, host.as_deref_mut())?;
        }
        for (name, value) in args.named {
            let key = PyKey::Str(name.to_string());
            self.put_key(&args.pos[0], key, value, host.as_deref_mut())?;
        }
        Ok(PyVal::None)
    }
}

macro_rules! set_methods {
    ($kind:expr) => {
        &[
            method($kind, "copy", 0, 0, NO, |vm, a, _| {
                let keys = vm.keys_of(&a.pos[0]).unwrap_or_default();
                vm.consume_fuel(keys.len() as u64 / 16)?;
                vm.new_set(&a, keys)
            }),
            method($kind, "union", 0, ANY, NO, |vm, a, host| {
                let keys = vm.set_with(&a, BinOp::BitOr, host)?;
                vm.new_set(&a, keys)
            }),
            method($kind, "intersection", 0, ANY, NO, |vm, a, host| {
                let keys = vm.set_with(&a, BinOp::BitAnd, host)?;
                vm.new_set(&a, keys)
            }),
            method($kind, "difference", 0, ANY, NO, |vm, a, host| {
                let keys = vm.set_with(&a, BinOp::Sub, host)?;
                vm.new_set(&a, keys)
            }),
            method($kind, "symmetric_difference", 1, 1, NO, |vm, a, host| {
                let keys = vm.set_with(&a, BinOp::BitXor, host)?;
                vm.new_set(&a, keys)
            }),
            method($kind, "isdisjoint", 1, 1, NO, |vm, a, host| {
                vm.set_test(&a.pos[0], &a.pos[1], true, host)
            }),
            method($kind, "issubset", 1, 1, NO, |vm, a, host| {
                vm.set_test(&a.pos[0], &a.pos[1], false, host)
            }),
            method($kind, "issuperset", 1, 1, NO, |vm, a, host| {
                vm.set_test(&a.pos[1], &a.pos[0], false, host)
            }),
        ]
    };
}

static SET_ALL: &[Native] = set_methods!(Kind::Set);
static FROZEN_ALL: &[Native] = set_methods!(Kind::FrozenSet);

impl PyVm {
    fn set_becomes(&mut self, args: &Args, op: BinOp, host: Host) -> Res {
        let keys = self.set_with(args, op, host)?;
        self.put_keys(id_of(args), keys)?;
        Ok(PyVal::None)
    }
}

static SET: &[Native] = &[
    method(Kind::Set, "add", 1, 1, NO, |vm, a, mut host| {
        let key = vm.set_key(&a.pos[1], host.as_deref_mut())?;
        vm.add_key(id_of(&a), key, host)?;
        Ok(PyVal::None)
    }),
    method(Kind::Set, "clear", 0, 0, NO, |vm, a, _| vm.clear(&a)),
    method(Kind::Set, "discard", 1, 1, NO, |vm, a, mut host| {
        let key = vm.key_to_find(&a.pos[1], host.as_deref_mut())?;
        vm.take_member(id_of(&a), &key, host)?;
        Ok(PyVal::None)
    }),
    method(Kind::Set, "remove", 1, 1, NO, |vm, a, mut host| {
        let key = vm.key_to_find(&a.pos[1], host.as_deref_mut())?;
        match vm.take_member(id_of(&a), &key, host)? {
            true => Ok(PyVal::None),
            false => Err(vm.err_with("KeyError", vec![a.at(1)])),
        }
    }),
    method(Kind::Set, "pop", 0, 0, NO, |vm, a, _| {
        let first = match vm.heap.get_mut(id_of(&a)) {
            Some(HeapObj::Set(keys)) if !keys.is_empty() => Some((keys.remove(0), keys.len())),
            _ => None,
        };
        match first {
            Some((key, len)) => {
                vm.heap.shrink(key.approx_size());
                vm.consume_fuel(len as u64 / 1024)?;
                vm.handed(key.to_val())
            }
            None => Err(vm.err_with("KeyError", vec![PyVal::text("pop from an empty set")])),
        }
    }),
    method(Kind::Set, "update", 0, ANY, NO, |vm, a, host| {
        vm.set_becomes(&a, BinOp::BitOr, host)
    }),
    method(
        Kind::Set,
        "intersection_update",
        0,
        ANY,
        NO,
        |vm, a, host| vm.set_becomes(&a, BinOp::BitAnd, host),
    ),
    method(Kind::Set, "difference_update", 0, ANY, NO, |vm, a, host| {
        vm.set_becomes(&a, BinOp::Sub, host)
    }),
    method(
        Kind::Set,
        "symmetric_difference_update",
        1,
        1,
        NO,
        |vm, a, host| vm.set_becomes(&a, BinOp::BitXor, host),
    ),
    method(Kind::Set, "__init__", 0, 1, NO, |vm, a, host| {
        let keys = match a.get(1) {
            Some(from) => vm.collect_keys(from, host)?,
            None => Vec::new(),
        };
        vm.put_keys(id_of(&a), keys)?;
        Ok(PyVal::None)
    }),
];

static KEYS: &[Native] = &[method(Kind::Keys, "isdisjoint", 1, 1, NO, |vm, a, host| {
    vm.set_test(&a.pos[0], &a.pos[1], true, host)
})];

static ITEMS: &[Native] = &[method(
    Kind::Items,
    "isdisjoint",
    1,
    1,
    NO,
    |vm, a, host| vm.set_test(&a.pos[0], &a.pos[1], true, host),
)];

static INT: &[Native] = &[
    method(Kind::Int, "bit_length", 0, 0, NO, |vm, a, _| {
        Ok(PyVal::Int(vm.big_arg(&a.pos[0]).bits() as i64))
    }),
    method(Kind::Int, "bit_count", 0, 0, NO, |vm, a, _| {
        Ok(PyVal::Int(vm.big_arg(&a.pos[0]).count_ones() as i64))
    }),
    method(Kind::Int, "conjugate", 0, 0, NO, |vm, a, _| {
        vm.unary(UnaryOp::Pos, a.at(0), None)
    }),
    method(Kind::Int, "is_integer", 0, 0, NO, |_, _, _| {
        Ok(PyVal::Bool(true))
    }),
    method(Kind::Int, "as_integer_ratio", 0, 0, NO, |vm, a, _| {
        let n = vm.unary(UnaryOp::Pos, a.at(0), None)?;
        vm.new_tuple(vec![n, PyVal::Int(1)])
    }),
    method(
        Kind::Int,
        "to_bytes",
        0,
        2,
        &["length", "byteorder", "signed"],
        |vm, a, _| vm.int_to_bytes(&a),
    ),
    func(
        "from_bytes",
        1,
        2,
        &["bytes", "byteorder", "signed"],
        |vm, a, host| vm.int_from_bytes(&a, host),
    ),
    method(Kind::Int, "__index__", 0, 0, NO, |vm, a, _| {
        vm.unary(UnaryOp::Pos, a.at(0), None)
    }),
    method(Kind::Int, "__and__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitAnd, false, h)
    }),
    method(Kind::Int, "__rand__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitAnd, true, h)
    }),
    method(Kind::Int, "__or__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitOr, false, h)
    }),
    method(Kind::Int, "__ror__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitOr, true, h)
    }),
    method(Kind::Int, "__xor__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitXor, false, h)
    }),
    method(Kind::Int, "__rxor__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitXor, true, h)
    }),
    method(Kind::Int, "__lshift__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::LShift, false, h)
    }),
    method(Kind::Int, "__rshift__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::RShift, false, h)
    }),
    method(Kind::Int, "__invert__", 0, 0, NO, |vm, a, _| {
        vm.unary(UnaryOp::BitNot, a.at(0), None)
    }),
];

static FLOAT: &[Native] = &[
    method(Kind::Float, "is_integer", 0, 0, NO, |_, a, _| {
        let x = a.pos[0].as_float().unwrap_or(0.0);
        Ok(PyVal::Bool(x.is_finite() && x.fract() == 0.0))
    }),
    method(Kind::Float, "conjugate", 0, 0, NO, |_, a, _| Ok(a.at(0))),
    method(Kind::Float, "as_integer_ratio", 0, 0, NO, |vm, a, _| {
        vm.ratio(a.pos[0].as_float().unwrap_or(0.0))
    }),
    method(Kind::Float, "hex", 0, 0, NO, |_, a, _| {
        let x = a.pos[0].as_float().unwrap_or(0.0);
        if !x.is_finite() {
            return Ok(PyVal::Str(crate::format::float_repr(x)));
        }
        let sign = if x.is_sign_negative() { "-" } else { "" };
        let (field, part) = (x.to_bits() >> 52 & 0x7ff, x.to_bits() & ((1 << 52) - 1));
        Ok(PyVal::Str(match (field, part) {
            (0, 0) => format!("{sign}0x0.0p+0"),
            (0, part) => format!("{sign}0x0.{part:013x}p-1022"),
            (field, part) => format!("{sign}0x1.{part:013x}p{:+}", field as i64 - 1023),
        }))
    }),
];

/// What `int` and `float` both have.
macro_rules! number_methods {
    ($kind:expr) => {
        &[
            method($kind, "__add__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Add, false, h)
            }),
            method($kind, "__radd__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Add, true, h)
            }),
            method($kind, "__sub__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Sub, false, h)
            }),
            method($kind, "__rsub__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Sub, true, h)
            }),
            method($kind, "__mul__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mul, false, h)
            }),
            method($kind, "__rmul__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mul, true, h)
            }),
            method($kind, "__truediv__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Div, false, h)
            }),
            method($kind, "__rtruediv__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Div, true, h)
            }),
            method($kind, "__floordiv__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::FloorDiv, false, h)
            }),
            method($kind, "__rfloordiv__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::FloorDiv, true, h)
            }),
            method($kind, "__mod__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mod, false, h)
            }),
            method($kind, "__rmod__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mod, true, h)
            }),
            method($kind, "__pow__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Pow, false, h)
            }),
            method($kind, "__rpow__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Pow, true, h)
            }),
            method($kind, "__neg__", 0, 0, NO, |vm, a, _| {
                vm.unary(UnaryOp::Neg, a.at(0), None)
            }),
            method($kind, "__pos__", 0, 0, NO, |vm, a, _| {
                vm.unary(UnaryOp::Pos, a.at(0), None)
            }),
            method($kind, "__abs__", 0, 0, NO, |vm, a, _| {
                match vm.num(&a.pos[0]) {
                    Some(Num::Float(x)) => Ok(PyVal::Float(x.abs())),
                    Some(n) => vm.new_int(n.big().unwrap_or_default().abs()),
                    None => Ok(a.at(0)),
                }
            }),
            method($kind, "__bool__", 0, 0, NO, |vm, a, _| {
                Ok(PyVal::Bool(vm.is_truthy(&a.pos[0])))
            }),
            method($kind, "__int__", 0, 0, NO, |vm, a, _| {
                match vm.num(&a.pos[0]) {
                    Some(Num::Float(x)) => vm.whole_of(x),
                    _ => vm.unary(UnaryOp::Pos, a.at(0), None),
                }
            }),
            method($kind, "__float__", 0, 0, NO, |vm, a, _| {
                vm.float_arg(&a.pos[0]).map(PyVal::Float)
            }),
            method($kind, "__round__", 0, 1, NO, |vm, a, _| {
                let digits = match a.get(1).filter(|d| !d.is_none()) {
                    Some(digits) => Some(vm.whole_arg(digits)?),
                    None => None,
                };
                match vm.num(&a.pos[0]) {
                    Some(n) => vm.rounded(&n, digits),
                    None => Ok(a.at(0)),
                }
            }),
        ]
    };
}

static INT_OPS: &[Native] = number_methods!(Kind::Int);
static FLOAT_OPS: &[Native] = number_methods!(Kind::Float);

macro_rules! compare_methods {
    ($kind:expr) => {
        &[
            method($kind, "__eq__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::Eq, h)
            }),
            method($kind, "__ne__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::NotEq, h)
            }),
            method($kind, "__lt__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::Lt, h)
            }),
            method($kind, "__le__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::LtE, h)
            }),
            method($kind, "__gt__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::Gt, h)
            }),
            method($kind, "__ge__", 1, 1, NO, |vm, a, h| {
                vm.named_compare(&a, CmpOp::GtE, h)
            }),
            method($kind, "__repr__", 0, 0, NO, |vm, a, h| {
                let text = vm.text_of(&a.pos[0], true, h)?;
                vm.new_text(text)
            }),
        ]
    };
}

macro_rules! hash_method {
    ($kind:expr) => {
        &[method($kind, "__hash__", 0, 0, NO, |vm, a, h| {
            vm.hash(&a.pos[0], h).map(PyVal::Int)
        })]
    };
}

/// `len`, `in` and the loop.
macro_rules! row_methods {
    ($kind:expr) => {
        &[
            method($kind, "__len__", 0, 0, NO, |vm, a, h| {
                vm.len_of(&a.pos[0], h).map(|n| PyVal::Int(n as i64))
            }),
            method($kind, "__iter__", 0, 0, NO, |vm, a, h| vm.iter(a.at(0), h)),
            method($kind, "__contains__", 1, 1, NO, |vm, a, h| {
                vm.contains(&a.pos[0], &a.pos[1], h).map(PyVal::Bool)
            }),
        ]
    };
}

macro_rules! item_methods {
    ($kind:expr) => {
        &[method($kind, "__getitem__", 1, 1, NO, |vm, a, h| {
            vm.get_item(&a.pos[0], &a.pos[1], h)
        })]
    };
}

macro_rules! add_methods {
    ($kind:expr) => {
        &[
            method($kind, "__add__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Add, false, h)
            }),
            method($kind, "__mul__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mul, false, h)
            }),
            method($kind, "__rmul__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Mul, true, h)
            }),
        ]
    };
}

macro_rules! change_methods {
    ($kind:expr) => {
        &[
            method($kind, "__setitem__", 2, 2, NO, |vm, a, h| {
                vm.set_item(&a.pos[0], a.at(1), a.at(2), h)?;
                Ok(PyVal::None)
            }),
            method($kind, "__delitem__", 1, 1, NO, |vm, a, h| {
                vm.del_item(&a.pos[0], &a.pos[1], h)?;
                Ok(PyVal::None)
            }),
        ]
    };
}

macro_rules! set_ops {
    ($kind:expr) => {
        &[
            method($kind, "__or__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::BitOr, false, h)
            }),
            method($kind, "__and__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::BitAnd, false, h)
            }),
            method($kind, "__sub__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::Sub, false, h)
            }),
            method($kind, "__xor__", 1, 1, NO, |vm, a, h| {
                vm.named_op(&a, BinOp::BitXor, false, h)
            }),
        ]
    };
}

macro_rules! step_methods {
    ($kind:expr) => {
        &[
            method($kind, "__iter__", 0, 0, NO, |_, a, _| Ok(a.at(0))),
            method($kind, "__next__", 0, 0, NO, |vm, a, host| {
                let id = id_of(&a);
                if matches!(vm.heap.get(id), Some(HeapObj::Generator(_))) {
                    let step = vm.advance(id, PyVal::None, host);
                    return vm.generator_step(step);
                }
                match vm.next(&a.pos[0], host)? {
                    Some(value) => Ok(value),
                    None => Err(vm.stop(PyVal::None)),
                }
            }),
        ]
    };
}

static GENERATOR: &[Native] = &[
    method(Kind::Generator, "send", 1, 1, NO, |vm, a, host| {
        let step = vm.advance(id_of(&a), a.at(1), host);
        vm.generator_step(step)
    }),
    method(Kind::Generator, "throw", 1, 3, NO, |vm, a, mut host| {
        let error = vm.thrown(&a, host.as_deref_mut())?;
        let step = vm.throw(id_of(&a), error, host);
        vm.generator_step(step)
    }),
    method(Kind::Generator, "close", 0, 0, NO, |vm, a, host| {
        vm.close(id_of(&a), host)
    }),
];

static PROPERTY: &[Native] = &[
    method(Kind::Property, "getter", 1, 1, NO, |vm, a, _| {
        vm.property_with(&a, 0)
    }),
    method(Kind::Property, "setter", 1, 1, NO, |vm, a, _| {
        vm.property_with(&a, 1)
    }),
    method(Kind::Property, "deleter", 1, 1, NO, |vm, a, _| {
        vm.property_with(&a, 2)
    }),
];

static SLICE: &[Native] = &[method(Kind::Slice, "indices", 1, 1, NO, |vm, a, host| {
    let len = vm.whole_arg(&a.pos[1])?;
    let Ok(len) = usize::try_from(len) else {
        return Err(vm.value_err("length should not be negative"));
    };
    let parts = match vm.heap.of(&a.pos[0]) {
        Some(HeapObj::Slice(parts)) => (**parts).clone(),
        _ => return Ok(PyVal::None),
    };
    let part = vm.part_of(&parts, len, host)?;
    Ok(PyVal::tuple(
        [part.from, part.to, part.step].map(PyVal::Int),
    ))
})];

macro_rules! call_method {
    ($kind:expr) => {
        &[method(
            $kind,
            "__call__",
            0,
            ANY,
            NAMES,
            |vm, mut a, host| {
                let callee = a.pos.remove(0);
                vm.call(&callee, a, host)
            },
        )]
    };
}

static FUNCTION: &[Native] = &[method(
    Kind::Function,
    "__get__",
    1,
    2,
    NO,
    |vm, a, _| match a.pos[1].is_none() {
        true => Ok(a.at(0)),
        false => vm.new_obj(HeapObj::BoundMethod {
            receiver: a.at(1),
            func: a.at(0),
        }),
    },
)];

static TYPE: &[Native] = &[
    method(Kind::Type, "mro", 0, 0, NO, |vm, a, _| {
        let mro = vm.class(id_of(&a)).map_or(Vec::new(), |c| c.mro.clone());
        vm.new_list(mro.into_iter().map(PyVal::Handle).collect())
    }),
    method(Kind::Type, "__subclasses__", 0, 0, NO, |vm, a, _| {
        vm.subclasses(id_of(&a))
    }),
    method(Kind::Type, "__init__", 0, ANY, NAMES, |_, _, _| {
        Ok(PyVal::None)
    }),
    method(Kind::Type, "__call__", 0, ANY, NAMES, |vm, a, host| {
        let id = id_of(&a);
        let args = a.after(1);
        match vm.class(id).is_some_and(|c| c.native) {
            true => vm.make_native(id, args, host),
            false => vm.construct_plain(id, args, host),
        }
    }),
    method(Kind::Type, "__instancecheck__", 1, 1, NO, |vm, a, _| {
        let of = vm.class_of(&a.pos[1]);
        Ok(PyVal::Bool(vm.is_subclass(of, id_of(&a))))
    }),
    method(
        Kind::Type,
        "__subclasscheck__",
        1,
        1,
        NO,
        |vm, a, _| match &a.pos[1] {
            PyVal::Handle(of) if vm.class(*of).is_some() => {
                Ok(PyVal::Bool(vm.is_subclass(*of, id_of(&a))))
            }
            _ => Err(vm.type_err("issubclass() arg 1 must be a class")),
        },
    ),
    func("__prepare__", 0, ANY, NAMES, |vm, _, _| {
        vm.new_dict(Vec::new())
    }),
];

static EXCEPTION: &[Native] = &[
    method(Kind::Exception, "__init__", 0, ANY, NAMES, |vm, a, _| {
        if !a.named.is_empty() {
            let of = vm.type_name(&a.pos[0]);
            return Err(vm.type_err(format!("{of}() takes no keyword arguments")));
        }
        let object = a.at(0);
        vm.set_exc_args(&object, a.after(1).pos);
        Ok(PyVal::None)
    }),
    method(Kind::Exception, "__str__", 0, 0, NO, |vm, a, host| {
        exception_text(vm, &a, false, host)
    }),
    method(Kind::Exception, "__repr__", 0, 0, NO, |vm, a, host| {
        exception_text(vm, &a, true, host)
    }),
    method(Kind::Exception, "with_traceback", 1, 1, NO, |_, a, _| {
        Ok(a.at(0))
    }),
    method(Kind::Exception, "add_note", 1, 1, NO, |vm, a, mut host| {
        let PyVal::Str(_) = &a.pos[1] else {
            let of = vm.type_name(&a.pos[1]);
            return Err(vm.type_err(format!("add_note() argument must be str, not {of}")));
        };
        let there = vm.try_attr(&a.pos[0], "__notes__", host.as_deref_mut())?;
        match there {
            Some(PyVal::Handle(id)) => vm.append(id, a.at(1))?,
            _ => {
                let notes = vm.new_list(vec![a.at(1)])?;
                vm.set_attr(&a.pos[0], "__notes__", notes, host)?;
            }
        }
        Ok(PyVal::None)
    }),
];

fn exception_text(vm: &mut PyVm, a: &Args, repr: bool, host: Host) -> Res {
    let args = vm.exc(&a.pos[0]).map_or(Vec::new(), |exc| exc.args.clone());
    let class = vm.class_of(&a.pos[0]);
    let text = vm.exception_text(class, &args, repr, host)?;
    vm.new_text(text)
}

static OBJECT: &[Native] = &[
    method(Kind::Object, "__init__", 0, ANY, NAMES, |vm, a, _| {
        // `int` and the like take their arguments in `__new__`.
        let value = crate::ops::has_value(vm, &a.pos[0]);
        match a.pos.len() == 1 && a.named.is_empty() || value {
            true => Ok(PyVal::None),
            false => {
                let why =
                    "object.__init__() takes exactly one argument (the instance to initialize)";
                Err(vm.type_err(why))
            }
        }
    }),
    func("__new__", 0, ANY, NAMES, |vm, a, host| {
        let id = match a.get(0) {
            Some(PyVal::Handle(id)) if vm.class(*id).is_some() => *id,
            None => return Err(vm.type_err("object.__new__(): not enough arguments")),
            Some(other) => {
                let of = vm.type_name(other);
                let why = format!("object.__new__(X): X is not a type object ({of})");
                return Err(vm.type_err(why));
            }
        };
        let args = a.after(1);
        match vm.class(id).map(|c| (c.native, c.base)) {
            Some((true, _)) => vm.make_native(id, args, host),
            Some((_, Kind::Type)) => vm.type_new(id, args, host),
            _ => vm.new_instance_of(id, &args, host),
        }
    }),
    func("__init_subclass__", 0, 1, NO, |_, _, _| Ok(PyVal::None)),
    func("__subclasshook__", 0, ANY, NO, |vm, _, _| {
        Ok(vm.not_implemented.clone())
    }),
    method(Kind::Object, "__repr__", 0, 0, NO, |vm, a, _| {
        let text = vm.object_text(&a.pos[0]);
        vm.new_text(text)
    }),
    method(Kind::Object, "__str__", 0, 0, NO, |vm, a, host| {
        let text = vm.text_of(&a.pos[0], true, host)?;
        vm.new_text(text)
    }),
    method(Kind::Object, "__format__", 1, 1, NO, |vm, a, host| {
        let spec = text_arg(vm, &a, 1, "__format__()")?;
        let text = vm.format_plain(&a.pos[0], &spec, host)?;
        vm.new_text(text)
    }),
    method(Kind::Object, "__eq__", 1, 1, NO, |vm, a, _| {
        match vm.is_same(&a.pos[0], &a.pos[1]) {
            true => Ok(PyVal::Bool(true)),
            false => Ok(vm.not_implemented.clone()),
        }
    }),
    method(Kind::Object, "__ne__", 1, 1, NO, |vm, a, host| {
        match vm.compare(CmpOp::Eq, &a.pos[0], &a.pos[1], host)? {
            PyVal::Bool(same) => Ok(PyVal::Bool(!same)),
            _ => Ok(vm.not_implemented.clone()),
        }
    }),
    method(Kind::Object, "__hash__", 0, 0, NO, |vm, a, host| {
        match &a.pos[0] {
            PyVal::Handle(id) if matches!(vm.heap.get(*id), Some(HeapObj::Instance(_))) => {
                Ok(PyVal::Int(id.0 as i64 * 4 + 0x1000))
            }
            other => vm.hash(other, host).map(PyVal::Int),
        }
    }),
    method(Kind::Object, "__setattr__", 2, 2, NO, |vm, a, host| {
        let name = text_arg(vm, &a, 1, "__setattr__()")?;
        match vm.heap.get(id_of(&a)) {
            // `type.__setattr__`
            Some(HeapObj::Class(class)) if !class.native => {
                vm.set_class_attr(id_of(&a), &name, a.at(2))?;
            }
            _ => vm.set_own_attr(id_of(&a), &name, a.at(2), host)?,
        }
        Ok(PyVal::None)
    }),
    method(Kind::Object, "__delattr__", 1, 1, NO, |vm, a, host| {
        let name = text_arg(vm, &a, 1, "__delattr__()")?;
        vm.del_own_attr(&a.pos[0], &name, host)?;
        Ok(PyVal::None)
    }),
    method(Kind::Object, "__getattribute__", 1, 1, NO, |vm, a, host| {
        let name = text_arg(vm, &a, 1, "__getattribute__()")?;
        let found = match (&a.pos[0], vm.heap.of(&a.pos[0])) {
            (PyVal::Handle(id), Some(HeapObj::Instance(_))) => vm.own_attr(*id, &name, host)?,
            _ => return vm.get_attr(&a.pos[0], &name, host),
        };
        found.ok_or_else(|| vm.no_attr(&a.pos[0], &name))
    }),
    method(Kind::Object, "__dir__", 0, 0, NO, |vm, a, _| {
        let names = vm.dir(&a.pos[0])?;
        vm.new_list(names.into_iter().map(PyVal::Str).collect())
    }),
];

macro_rules! tables {
    ($($name:ident = $table:ident!($kind:expr);)*) => {
        $(static $name: &[Native] = $table!($kind);)*
    };
}

tables! {
    INT_COMPARE = compare_methods!(Kind::Int);
    FLOAT_COMPARE = compare_methods!(Kind::Float);
    STR_COMPARE = compare_methods!(Kind::Str);
    BYTES_COMPARE = compare_methods!(Kind::Bytes);
    TUPLE_COMPARE = compare_methods!(Kind::Tuple);
    LIST_COMPARE = compare_methods!(Kind::List);
    DICT_COMPARE = compare_methods!(Kind::Dict);
    SET_COMPARE = compare_methods!(Kind::Set);
    FROZEN_COMPARE = compare_methods!(Kind::FrozenSet);
    DEQUE_COMPARE = compare_methods!(Kind::Deque);
    INT_HASH = hash_method!(Kind::Int);
    FLOAT_HASH = hash_method!(Kind::Float);
    STR_HASH = hash_method!(Kind::Str);
    BYTES_HASH = hash_method!(Kind::Bytes);
    TUPLE_HASH = hash_method!(Kind::Tuple);
    FROZEN_HASH = hash_method!(Kind::FrozenSet);
    STR_ROW = row_methods!(Kind::Str);
    BYTES_ROW = row_methods!(Kind::Bytes);
    TUPLE_ROW = row_methods!(Kind::Tuple);
    LIST_ROW = row_methods!(Kind::List);
    DICT_ROW = row_methods!(Kind::Dict);
    SET_ROW = row_methods!(Kind::Set);
    FROZEN_ROW = row_methods!(Kind::FrozenSet);
    DEQUE_ROW = row_methods!(Kind::Deque);
    RANGE_ROW = row_methods!(Kind::Range);
    KEYS_ROW = row_methods!(Kind::Keys);
    VALUES_ROW = row_methods!(Kind::Values);
    ITEMS_ROW = row_methods!(Kind::Items);
    STR_ITEM = item_methods!(Kind::Str);
    BYTES_ITEM = item_methods!(Kind::Bytes);
    TUPLE_ITEM = item_methods!(Kind::Tuple);
    LIST_ITEM = item_methods!(Kind::List);
    DEQUE_ITEM = item_methods!(Kind::Deque);
    RANGE_ITEM = item_methods!(Kind::Range);
    STR_ADD = add_methods!(Kind::Str);
    BYTES_ADD = add_methods!(Kind::Bytes);
    TUPLE_ADD = add_methods!(Kind::Tuple);
    LIST_ADD = add_methods!(Kind::List);
    DEQUE_ADD = add_methods!(Kind::Deque);
    LIST_CHANGE = change_methods!(Kind::List);
    DICT_CHANGE = change_methods!(Kind::Dict);
    DEQUE_CHANGE = change_methods!(Kind::Deque);
    SET_OPS = set_ops!(Kind::Set);
    FROZEN_OPS = set_ops!(Kind::FrozenSet);
    KEYS_OPS = set_ops!(Kind::Keys);
    ITEMS_OPS = set_ops!(Kind::Items);
    GENERATOR_STEP = step_methods!(Kind::Generator);
    ZIP_STEP = step_methods!(Kind::Zip);
    MAP_STEP = step_methods!(Kind::Map);
    FILTER_STEP = step_methods!(Kind::Filter);
    ENUMERATE_STEP = step_methods!(Kind::Enumerate);
    REVERSED_STEP = step_methods!(Kind::Reversed);
    ITERATOR_STEP = step_methods!(Kind::Iterator);
    FUNCTION_CALL = call_method!(Kind::Function);
    METHOD_CALL = call_method!(Kind::Method);
    BUILTIN_CALL = call_method!(Kind::Builtin);
}

/// The item of a dict, for which a class derived from it can have a `__missing__`.
static DICT_ITEM: &[Native] = &[
    method(Kind::Object, "__getitem__", 1, 1, NO, |vm, a, host| {
        let inner = vm.plain(a.at(0));
        vm.item_or_missing(&a.pos[0], &inner, &a.pos[1], host)
    }),
    method(Kind::Dict, "__or__", 1, 1, NO, |vm, a, h| {
        vm.named_op(&a, BinOp::BitOr, false, h)
    }),
    method(Kind::Dict, "__reversed__", 0, 0, NO, |vm, a, h| {
        vm.reversed(&a.pos[0], h)
    }),
];

/// What a type of the interpreter has.
pub(crate) fn methods(kind: Kind) -> Vec<&'static Native> {
    let tables: &[&'static [Native]] = match kind {
        Kind::Object => &[OBJECT],
        Kind::Type => &[TYPE],
        Kind::Int => &[INT, INT_OPS, INT_COMPARE, INT_HASH],
        Kind::Float => &[FLOAT, FLOAT_OPS, FLOAT_COMPARE, FLOAT_HASH],
        Kind::Str => &[STR, STR_COMPARE, STR_HASH, STR_ROW, STR_ITEM, STR_ADD],
        Kind::Bytes => &[
            BYTES,
            BYTES_BY_TEXT,
            BYTES_CASES,
            BYTES_COMPARE,
            BYTES_HASH,
            BYTES_ROW,
            BYTES_ITEM,
            BYTES_ADD,
        ],
        Kind::Tuple => &[
            TUPLE,
            TUPLE_COMPARE,
            TUPLE_HASH,
            TUPLE_ROW,
            TUPLE_ITEM,
            TUPLE_ADD,
        ],
        Kind::List => &[
            LIST,
            LIST_COMPARE,
            LIST_ROW,
            LIST_ITEM,
            LIST_ADD,
            LIST_CHANGE,
        ],
        Kind::Dict => &[DICT, DICT_COMPARE, DICT_ROW, DICT_ITEM, DICT_CHANGE],
        Kind::Set => &[SET, SET_ALL, SET_COMPARE, SET_ROW, SET_OPS],
        Kind::FrozenSet => &[
            FROZEN_ALL,
            FROZEN_COMPARE,
            FROZEN_HASH,
            FROZEN_ROW,
            FROZEN_OPS,
        ],
        Kind::Deque => &[
            DEQUE,
            DEQUE_COMPARE,
            DEQUE_ROW,
            DEQUE_ITEM,
            DEQUE_ADD,
            DEQUE_CHANGE,
        ],
        Kind::Range => &[RANGE, RANGE_ROW, RANGE_ITEM],
        Kind::Keys => &[KEYS, KEYS_ROW, KEYS_OPS],
        Kind::Values => &[VALUES_ROW],
        Kind::Items => &[ITEMS, ITEMS_ROW, ITEMS_OPS],
        Kind::Generator => &[GENERATOR, GENERATOR_STEP],
        Kind::Zip => &[ZIP_STEP],
        Kind::Map => &[MAP_STEP],
        Kind::Filter => &[FILTER_STEP],
        Kind::Enumerate => &[ENUMERATE_STEP],
        Kind::Reversed => &[REVERSED_STEP],
        Kind::Iterator => &[ITERATOR_STEP],
        Kind::Property => &[PROPERTY],
        Kind::Slice => &[SLICE],
        Kind::Function => &[FUNCTION, FUNCTION_CALL],
        Kind::Method => &[METHOD_CALL],
        Kind::Builtin => &[BUILTIN_CALL],
        Kind::Exception => &[EXCEPTION],
        _ => &[],
    };
    tables.iter().flat_map(|table| table.iter()).collect()
}
