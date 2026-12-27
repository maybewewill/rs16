//! Iterators: what a `for` goes through, and what `zip`, `map` and the others give.

use crate::builtins::Args;
use crate::error::PyError;
use crate::ops::range_len;
use crate::run::LONG;
use crate::value::{HeapObj, IterObj, Kind, NativeObjKind, ObjId, PyIter, PyKey, PyVal, View};
use crate::vm::{Host, MAX_SEQ_LEN, PyVm, Res};

/// How many iterators may be inside each other.
const DEEPEST: u8 = 100;

/// Looks at the item at `at` of an iterator's list, or changes the iterator.
enum Step {
    Item(PyVal),
    End,
    /// It needs other values first.
    Work,
}

impl PyVm {
    pub(crate) fn not_iterable(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!("'{of}' object is not iterable"))
    }

    pub(crate) fn new_iter(&mut self, iter: PyIter, inside: &[&PyVal]) -> Res {
        let deep = |v: &&PyVal| match self.heap.of(v) {
            Some(HeapObj::Iter(it)) => it.depth,
            Some(HeapObj::Generator(_)) => 0,
            _ => 0,
        };
        let depth = inside.iter().map(deep).max().map_or(0, |deep| deep + 1);
        if depth > DEEPEST {
            return Err(self.value_err("the iterators are too deeply nested"));
        }
        self.new_obj(HeapObj::Iter(IterObj { iter, depth }))
    }

    /// `iter(value)`.
    pub(crate) fn iter(&mut self, value: PyVal, mut host: Host) -> Res {
        let id = match value {
            PyVal::Str(text) => return self.new_iter(PyIter::Text { text, at: 0 }, &[]),
            PyVal::Tuple(_) => return self.new_iter(PyIter::Seq { of: value, at: 0 }, &[]),
            PyVal::Handle(id) => id,
            other => return Err(self.not_iterable(&other)),
        };
        let iter = match self.heap.get(id) {
            Some(HeapObj::Iter(_) | HeapObj::Generator(_)) => return Ok(value),
            Some(HeapObj::List(_)) => PyIter::Seq { of: value, at: 0 },
            Some(HeapObj::Deque { items, changes, .. }) => PyIter::Deque {
                of: id,
                at: 0,
                left: items.len(),
                changes: *changes,
            },
            Some(HeapObj::Dict(entries)) => PyIter::Dict {
                dict: id,
                what: View::Keys,
                at: 0,
                len: entries.len(),
            },
            Some(HeapObj::View { dict, what }) => PyIter::Dict {
                dict: *dict,
                what: *what,
                at: 0,
                len: match self.heap.get(*dict) {
                    Some(HeapObj::Dict(entries)) => entries.len(),
                    _ => 0,
                },
            },
            Some(set @ (HeapObj::Set(_) | HeapObj::FrozenSet(_))) => PyIter::Set {
                set: id,
                at: 0,
                len: set.members().map_or(0, <[PyKey]>::len),
            },
            Some(HeapObj::Range { start, stop, step }) => PyIter::Range {
                next: *start,
                step: *step,
                left: range_len(*start, *stop, *step),
            },
            Some(HeapObj::Bytes(bytes)) => PyIter::Bytes {
                bytes: bytes.clone(),
                at: 0,
            },
            Some(HeapObj::Instance(_) | HeapObj::Class(_)) => {
                let own = self.special(&value, "__iter__");
                if own.as_ref().is_some_and(PyVal::is_none) {
                    return Err(self.not_iterable(&value));
                }
                if own.is_some() {
                    let it =
                        self.call_special(&value, "__iter__", Vec::new(), host.as_deref_mut())?;
                    let it = it.unwrap_or(PyVal::None);
                    let fine = match self.heap.of(&it) {
                        Some(HeapObj::Iter(_) | HeapObj::Generator(_)) => true,
                        _ => self.special(&it, "__next__").is_some(),
                    };
                    if !fine {
                        let of = self.type_name(&it);
                        let why = format!("iter() returned non-iterator of type '{of}'");
                        return Err(self.type_err(why));
                    }
                    return Ok(it);
                }
                let inner = self.plain(value.clone());
                if !matches!(&inner, PyVal::Handle(other) if *other == id) {
                    return self.iter(inner, host);
                }
                if self.special(&value, "__getitem__").is_none() {
                    return Err(self.not_iterable(&value));
                }
                PyIter::Index { of: value, at: 0 }
            }
            Some(HeapObj::Native(NativeObjKind::Storage)) => {
                let keys = host.map_or(Vec::new(), |h| {
                    h.storage_snapshot_map()
                        .into_keys()
                        .map(PyVal::Str)
                        .collect()
                });
                let list = self.new_list(keys)?;
                PyIter::Seq { of: list, at: 0 }
            }
            _ => return Err(self.not_iterable(&value)),
        };
        self.new_iter(iter, &[])
    }

    fn entry(&self, dict: ObjId, what: View, at: usize) -> Res<Option<PyVal>> {
        let Some(HeapObj::Dict(entries)) = self.heap.get(dict) else {
            return Ok(None);
        };
        let Some((key, value)) = entries.get(at) else {
            return Ok(None);
        };
        Ok(Some(match what {
            View::Keys => key.to_val(),
            View::Values => value.clone(),
            View::Items => {
                let pair = vec![key.to_val(), value.clone()];
                self.check_depth(&pair)?;
                PyVal::tuple(pair)
            }
        }))
    }

    fn set_iter(&mut self, id: ObjId, new: PyIter) {
        if let Some(HeapObj::Iter(it)) = self.heap.get_mut(id) {
            it.iter = new;
        }
    }

    fn changed(&self, what: &str) -> PyError {
        self.runtime_err(
            "RuntimeError",
            format!("{what} changed size during iteration"),
        )
    }

    /// The next item, where no code of the plugin has to run.
    fn quick(&mut self, id: ObjId) -> Res<Step> {
        let Some(HeapObj::Iter(it)) = self.heap.get(id) else {
            return Ok(Step::End);
        };
        let (item, new) = match &it.iter {
            PyIter::Done => return Ok(Step::End),
            PyIter::Range { left: 0, .. } => (None, PyIter::Done),
            PyIter::Range { next, step, left } => {
                let new = PyIter::Range {
                    next: next.wrapping_add(*step),
                    step: *step,
                    left: left - 1,
                };
                (Some(PyVal::Int(*next)), new)
            }
            PyIter::Seq { of, at } => {
                let item = match of {
                    PyVal::Tuple(items) => items.get(*at),
                    _ => match self.heap.of(of) {
                        Some(HeapObj::List(items)) => items.get(*at),
                        _ => None,
                    },
                };
                let item = item.cloned();
                // Only the place changes: the list or tuple stays where it is.
                if item.is_some()
                    && let Some(HeapObj::Iter(it)) = self.heap.get_mut(id)
                    && let PyIter::Seq { at, .. } = &mut it.iter
                {
                    *at += 1;
                    return Ok(item.map_or(Step::End, Step::Item));
                }
                (None, PyIter::Done)
            }
            PyIter::Text { text, at } => {
                let Some(letter) = text.get(*at..).and_then(|rest| rest.chars().next()) else {
                    self.set_iter(id, PyIter::Done);
                    return Ok(Step::End);
                };
                if let Some(HeapObj::Iter(it)) = self.heap.get_mut(id)
                    && let PyIter::Text { at, .. } = &mut it.iter
                {
                    *at += letter.len_utf8();
                }
                return Ok(Step::Item(PyVal::Str(letter.to_string())));
            }
            PyIter::Bytes { bytes, at } => match bytes.get(*at) {
                Some(byte) => {
                    let new = PyIter::Bytes {
                        bytes: bytes.clone(),
                        at: at + 1,
                    };
                    (Some(PyVal::Int((*byte).into())), new)
                }
                None => (None, PyIter::Done),
            },
            PyIter::Dict {
                dict,
                what,
                at,
                len,
            } => {
                let (dict, what, at, len) = (*dict, *what, *at, *len);
                let now = match self.heap.get(dict) {
                    Some(HeapObj::Dict(entries)) => entries.len(),
                    _ => 0,
                };
                if now != len {
                    return Err(self.changed("dictionary"));
                }
                match self.entry(dict, what, at)? {
                    Some(item) => {
                        let at = at + 1;
                        (
                            Some(item),
                            PyIter::Dict {
                                dict,
                                what,
                                at,
                                len,
                            },
                        )
                    }
                    None => (None, PyIter::Done),
                }
            }
            PyIter::Set { set, at, len } => {
                let (set, at, len) = (*set, *at, *len);
                let Some(keys) = self.heap.get(set).and_then(HeapObj::members) else {
                    return Ok(Step::End);
                };
                if keys.len() != len {
                    return Err(self.changed("Set"));
                }
                match keys.get(at) {
                    Some(key) => (
                        Some(key.to_val()),
                        PyIter::Set {
                            set,
                            at: at + 1,
                            len,
                        },
                    ),
                    None => (None, PyIter::Done),
                }
            }
            PyIter::Deque { left: 0, .. } => (None, PyIter::Done),
            PyIter::Deque {
                of,
                at,
                left,
                changes,
            } => {
                let (of, at, left, before) = (*of, *at, *left, *changes);
                let Some(HeapObj::Deque { items, changes, .. }) = self.heap.get(of) else {
                    return Ok(Step::End);
                };
                if *changes != before {
                    self.set_iter(id, PyIter::Done);
                    return Err(self.runtime_err("RuntimeError", "deque mutated during iteration"));
                }
                let new = PyIter::Deque {
                    of,
                    at: at + 1,
                    left: left - 1,
                    changes: before,
                };
                (items.get(at).cloned(), new)
            }
            PyIter::Reversed { of, left } => {
                let at = left.wrapping_sub(1);
                let item = match of {
                    PyVal::Tuple(items) => items.get(at).cloned(),
                    PyVal::Str(text) => text.chars().nth(at).map(|c| PyVal::Str(c.to_string())),
                    _ => match self.heap.of(of) {
                        Some(HeapObj::List(items)) => items.get(at).cloned(),
                        Some(HeapObj::Deque { items, .. }) => items.get(at).cloned(),
                        Some(HeapObj::Bytes(bytes)) => {
                            bytes.get(at).map(|b| PyVal::Int((*b).into()))
                        }
                        _ => return Ok(Step::Work),
                    },
                };
                if item.is_some()
                    && let Some(HeapObj::Iter(it)) = self.heap.get_mut(id)
                    && let PyIter::Reversed { left, .. } = &mut it.iter
                {
                    *left -= 1;
                    return Ok(item.map_or(Step::End, Step::Item));
                }
                (None, PyIter::Done)
            }
            PyIter::ReversedDict { dict, what, left } => {
                let (dict, what, left) = (*dict, *what, *left);
                let item = match left.checked_sub(1) {
                    Some(at) => self.entry(dict, what, at)?,
                    None => None,
                };
                match item {
                    Some(item) => {
                        let left = left - 1;
                        (Some(item), PyIter::ReversedDict { dict, what, left })
                    }
                    None => (None, PyIter::Done),
                }
            }
            _ => return Ok(Step::Work),
        };
        self.set_iter(id, new);
        Ok(item.map_or(Step::End, Step::Item))
    }

    /// The next value of an iterator, `None` after the last one.
    pub(crate) fn next(&mut self, it: &PyVal, host: Host) -> Res<Option<PyVal>> {
        let PyVal::Handle(id) = it else {
            return Err(self.no_iterator(it));
        };
        match self.heap.get(*id) {
            Some(HeapObj::Iter(_)) => {}
            Some(HeapObj::Generator(_)) => {
                self.consume_fuel(1)?;
                return Ok(self.advance(*id, PyVal::None, host)?.ok());
            }
            Some(HeapObj::Instance(_)) if self.has_special(it, "__next__") => {
                return match self.call_special(it, "__next__", Vec::new(), host) {
                    Err(error) if error.exception_kind() == "StopIteration" => Ok(None),
                    other => other,
                };
            }
            _ => return Err(self.no_iterator(it)),
        }
        let item = match self.quick(*id)? {
            Step::Item(item) => {
                return self.copied(item).map(Some);
            }
            Step::End => return Ok(None),
            Step::Work => self.work(*id, host)?,
        };
        if item.is_none() {
            self.set_iter(*id, PyIter::Done);
        }
        Ok(item)
    }

    fn no_iterator(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!("'{of}' object is not an iterator"))
    }

    fn work(&mut self, id: ObjId, mut host: Host) -> Res<Option<PyVal>> {
        self.consume_fuel(1)?;
        let Some(HeapObj::Iter(it)) = self.heap.get(id) else {
            return Ok(None);
        };
        match it.iter.clone() {
            PyIter::Enumerate { inner, next } => {
                let Some(item) = self.next(&inner, host.as_deref_mut())? else {
                    return Ok(None);
                };
                let one = PyVal::Int(1);
                let after = self.binary(crate::ast::BinOp::Add, next.clone(), one, None)?;
                self.set_iter(id, PyIter::Enumerate { inner, next: after });
                self.new_tuple(vec![next, item]).map(Some)
            }
            PyIter::Zip { inners, strict } => {
                let mut row = Vec::with_capacity(inners.len());
                for (at, inner) in inners.iter().enumerate() {
                    match self.next(inner, host.as_deref_mut())? {
                        Some(item) => row.push(item),
                        None if strict && at > 0 => {
                            return Err(self.uneven(at + 1, "shorter"));
                        }
                        None if strict => {
                            for (at, inner) in inners.iter().enumerate().skip(1) {
                                if self.next(inner, host.as_deref_mut())?.is_some() {
                                    return Err(self.uneven(at + 1, "longer"));
                                }
                            }
                            return Ok(None);
                        }
                        None => return Ok(None),
                    }
                }
                match row.is_empty() {
                    true => Ok(None),
                    false => self.new_tuple(row).map(Some),
                }
            }
            PyIter::Map { func, inners } => {
                let mut row = Vec::with_capacity(inners.len());
                for inner in &inners {
                    match self.next(inner, host.as_deref_mut())? {
                        Some(item) => row.push(item),
                        None => return Ok(None),
                    }
                }
                self.call(&func, Args::of(row), host).map(Some)
            }
            PyIter::Filter { func, inner } => {
                while let Some(item) = self.next(&inner, host.as_deref_mut())? {
                    self.consume_fuel(1)?;
                    let keep = if func.is_none() {
                        self.truth(&item, host.as_deref_mut())?
                    } else {
                        let said = self.call1(&func, item.clone(), host.as_deref_mut())?;
                        self.truth(&said, host.as_deref_mut())?
                    };
                    if keep {
                        return Ok(Some(item));
                    }
                }
                Ok(None)
            }
            PyIter::Call { func, until } => {
                let item = self.call(&func, Args::default(), host.as_deref_mut())?;
                match self.equal(&item, &until, host)? {
                    true => Ok(None),
                    false => Ok(Some(item)),
                }
            }
            PyIter::Index { of, at } => {
                let item = match self.get_item(&of, &PyVal::Int(at), host) {
                    Err(error)
                        if matches!(error.exception_kind(), "IndexError" | "StopIteration") =>
                    {
                        return Ok(None);
                    }
                    other => other?,
                };
                self.set_iter(id, PyIter::Index { of, at: at + 1 });
                Ok(Some(item))
            }
            // An object with `__len__` and `__getitem__`.
            PyIter::Reversed { of, left } => {
                let Some(at) = left.checked_sub(1) else {
                    return Ok(None);
                };
                let item = self.get_item(&of, &PyVal::Int(at as i64), host)?;
                self.set_iter(id, PyIter::Reversed { of, left: at });
                Ok(Some(item))
            }
            _ => Ok(None),
        }
    }

    fn uneven(&self, at: usize, than: &str) -> PyError {
        let others = match at {
            2 => "1".to_string(),
            n => format!("s 1-{}", n - 1),
        };
        let space = if at == 2 { " " } else { "" };
        self.value_err(format!(
            "zip() argument {at} is {than} than argument{space}{others}"
        ))
    }

    /// All values of anything that can be gone through.
    pub(crate) fn collect_items(&mut self, value: &PyVal, mut host: Host) -> Res<Vec<PyVal>> {
        let plain = match self.heap.of(value) {
            None => true,
            Some(HeapObj::Instance(_) | HeapObj::Class(_)) => {
                let inner = self.plain(value.clone());
                if self.special(value, "__iter__").is_none() && !self.is_same(&inner, value) {
                    return self.collect_items(&inner, host);
                }
                false
            }
            Some(obj) => !matches!(
                obj,
                HeapObj::Iter(_) | HeapObj::Generator(_) | HeapObj::Native(_)
            ),
        };
        if plain {
            let items = self.to_vec(value)?;
            self.consume_fuel(items.len() as u64 / 16)?;
            let bytes: usize = items.iter().map(PyVal::approx_size).sum();
            self.check_memory_budget(bytes)?;
            return Ok(items);
        }
        let it = self.iter(value.clone(), host.as_deref_mut())?;
        let mut items = Vec::new();
        let (mut bytes, mut checked) = (0, 0);
        while let Some(item) = self.next(&it, host.as_deref_mut())? {
            self.consume_fuel(1)?;
            bytes += item.approx_size();
            if bytes - checked > 4096 {
                self.check_memory_budget(bytes)?;
                checked = bytes;
            }
            items.push(item);
            self.may_have(items.len())?;
        }
        self.check_memory_budget(bytes)?;
        Ok(items)
    }

    /// The rest of an iterator, which goes on giving it.
    pub(crate) fn settled(&mut self, it: &PyVal, host: Host) -> Res<Vec<PyVal>> {
        let PyVal::Handle(id) = it else {
            return Ok(Vec::new());
        };
        if let Some(HeapObj::Iter(IterObj {
            iter: PyIter::Seq { of, at },
            ..
        })) = self.heap.get(*id)
        {
            let (of, at) = (of.clone(), *at);
            return Ok(self.to_vec(&of)?.split_off(at));
        }
        let items = self.collect_items(it, host)?;
        let list = self.new_list(items.clone())?;
        self.set_iter(*id, PyIter::Seq { of: list, at: 0 });
        Ok(items)
    }

    /// The values of a list or of something else that has all of them there already.
    pub fn to_vec(&mut self, value: &PyVal) -> Res<Vec<PyVal>> {
        let items = self.all_of(value)?;
        let texts = items.iter().filter_map(PyVal::as_str);
        let long: usize = texts.map(str::len).filter(|len| *len > LONG).sum();
        self.pay_copy(long)?;
        Ok(items)
    }

    /// The same, where the texts among them are few.
    pub fn all_of(&self, value: &PyVal) -> Res<Vec<PyVal>> {
        let keys = |keys: &[PyKey]| keys.iter().map(PyKey::to_val).collect::<Vec<_>>();
        let items = match value {
            PyVal::Str(text) => {
                self.may_have(text.len().min(MAX_SEQ_LEN * 4) / 4)?;
                text.chars().map(|c| PyVal::Str(c.to_string())).collect()
            }
            PyVal::Tuple(items) => items.to_vec(),
            PyVal::Handle(id) => match self.heap.get(*id) {
                Some(HeapObj::List(items)) => {
                    self.check_memory_budget(items.len() * 24)?;
                    items.clone()
                }
                Some(HeapObj::Deque { items, .. }) => items.iter().cloned().collect(),
                Some(HeapObj::Dict(entries)) => entries.iter().map(|(k, _)| k.to_val()).collect(),
                Some(HeapObj::Set(all)) => keys(all),
                Some(HeapObj::FrozenSet(all)) => keys(all),
                Some(HeapObj::Bytes(bytes)) => {
                    bytes.iter().map(|b| PyVal::Int((*b).into())).collect()
                }
                Some(HeapObj::Range { start, stop, step }) => {
                    let len = range_len(*start, *stop, *step);
                    self.may_have(usize::try_from(len).unwrap_or(usize::MAX))?;
                    self.check_memory_budget(len as usize * 24)?;
                    (0..len as i64)
                        .map(|n| PyVal::Int(start + n * step))
                        .collect()
                }
                Some(HeapObj::View { dict, what }) => match self.heap.get(*dict) {
                    Some(HeapObj::Dict(entries)) => {
                        let count = 0..entries.len();
                        let all = count.filter_map(|at| self.entry(*dict, *what, at).transpose());
                        all.collect::<Res<_>>()?
                    }
                    _ => Vec::new(),
                },
                Some(HeapObj::Iter(IterObj {
                    iter: PyIter::Seq { of, at },
                    ..
                })) => self.all_of(of)?.split_off(*at),
                Some(HeapObj::Instance(_)) => {
                    let inner = self.plain(value.clone());
                    match self.is_same(&inner, value) {
                        true => return Err(self.not_iterable(value)),
                        false => return self.all_of(&inner),
                    }
                }
                _ => return Err(self.not_iterable(value)),
            },
            _ => return Err(self.not_iterable(value)),
        };
        self.may_have(items.len())?;
        Ok(items)
    }

    /// `reversed(value)`.
    pub(crate) fn reversed(&mut self, value: &PyVal, mut host: Host) -> Res {
        if let Some(it) =
            self.call_special(value, "__reversed__", Vec::new(), host.as_deref_mut())?
        {
            return Ok(it);
        }
        let own = self.special(value, "__getitem__").is_some();
        let of = if own {
            value.clone()
        } else {
            self.plain(value.clone())
        };
        let iter = match self.heap.of(&of) {
            Some(HeapObj::Range { start, stop, step }) => {
                let left = range_len(*start, *stop, *step);
                PyIter::Range {
                    next: start.wrapping_add((left as i64).wrapping_sub(1).wrapping_mul(*step)),
                    step: step.wrapping_neg(),
                    left,
                }
            }
            Some(HeapObj::Dict(entries)) => {
                let PyVal::Handle(dict) = of else {
                    return Err(self.not_iterable(value));
                };
                PyIter::ReversedDict {
                    dict,
                    what: View::Keys,
                    left: entries.len(),
                }
            }
            Some(HeapObj::View { dict, what }) => {
                let (dict, what) = (*dict, *what);
                let left = self.len_of(&PyVal::Handle(dict), None)?;
                PyIter::ReversedDict { dict, what, left }
            }
            _ => {
                let kind = self.kind_of(&of);
                let row = matches!(
                    kind,
                    Kind::List | Kind::Tuple | Kind::Str | Kind::Bytes | Kind::Deque
                );
                let zipped = matches!(kind, Kind::Zip | Kind::Map | Kind::Enumerate | Kind::Filter);
                if !row && !own || zipped {
                    let of = self.type_name(value);
                    return Err(self.type_err(format!("'{of}' object is not reversible")));
                }
                // A text would be gone through again for each letter.
                let of = match &of {
                    PyVal::Str(_) => PyVal::tuple(self.to_vec(&of)?),
                    _ => of,
                };
                let left = self.len_of(&of, host)?;
                PyIter::Reversed { of, left }
            }
        };
        self.new_iter(iter, &[])
    }

    // Sorting

    /// Sorts as `sorted(items, key=key, reverse=reverse)`: equal ones keep their order.
    pub(crate) fn sort(
        &mut self,
        items: Vec<PyVal>,
        key: Option<&PyVal>,
        reverse: bool,
        mut host: Host,
    ) -> Res<Vec<PyVal>> {
        let len = items.len();
        self.consume_fuel(len as u64)?;
        let mut keys = Vec::new();
        if let Some(key) = key {
            for item in &items {
                keys.push(self.call1(key, item.clone(), host.as_deref_mut())?);
            }
        }
        let by = if key.is_some() { &keys } else { &items };
        let mut order: Vec<usize> = (0..len).collect();
        let rounds = u64::from(usize::BITS - len.leading_zeros());
        let ints = by.iter().all(|v| matches!(v, PyVal::Int(_)));
        let floats = by
            .iter()
            .all(|v| matches!(v, PyVal::Float(x) if !x.is_nan()));
        let texts = by.iter().all(|v| matches!(v, PyVal::Str(_)));
        if ints || floats || texts {
            let letters: usize = by.iter().filter_map(PyVal::as_str).map(str::len).sum();
            self.consume_fuel(rounds * (len as u64 / 8 + letters as u64 / 256))?;
            order.sort_by(|a, b| {
                let order = match (&by[*a], &by[*b]) {
                    (PyVal::Int(a), PyVal::Int(b)) => a.cmp(b),
                    (PyVal::Str(a), PyVal::Str(b)) => a.cmp(b),
                    (PyVal::Float(a), PyVal::Float(b)) => {
                        a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => std::cmp::Ordering::Equal,
                };
                if reverse { order.reverse() } else { order }
            });
        } else {
            order = self.merge_sort(order, by, reverse, host)?;
        }
        let mut items: Vec<Option<PyVal>> = items.into_iter().map(Some).collect();
        Ok(order
            .into_iter()
            .filter_map(|at| items[at].take())
            .collect())
    }

    fn merge_sort(
        &mut self,
        mut order: Vec<usize>,
        by: &[PyVal],
        reverse: bool,
        mut host: Host,
    ) -> Res<Vec<usize>> {
        let before = |vm: &mut Self, a: usize, b: usize, host: Host| match reverse {
            false => vm.less(&by[a], &by[b], host),
            true => vm.less(&by[b], &by[a], host),
        };
        const RUN: usize = 8;
        for run in order.chunks_mut(RUN) {
            for at in 1..run.len() {
                let mut place = at;
                while place > 0 {
                    self.consume_fuel(1)?;
                    if !before(self, run[place], run[place - 1], host.as_deref_mut())? {
                        break;
                    }
                    run.swap(place, place - 1);
                    place -= 1;
                }
            }
        }
        let mut width = RUN;
        while width < order.len() {
            let mut out = Vec::with_capacity(order.len());
            for pair in order.chunks(width * 2) {
                let (a, b) = pair.split_at(width.min(pair.len()));
                let (mut i, mut j) = (0, 0);
                while i < a.len() && j < b.len() {
                    self.consume_fuel(1)?;
                    if before(self, b[j], a[i], host.as_deref_mut())? {
                        out.push(b[j]);
                        j += 1;
                    } else {
                        out.push(a[i]);
                        i += 1;
                    }
                }
                out.extend(&a[i..]);
                out.extend(&b[j..]);
            }
            order = out;
            width *= 2;
        }
        Ok(order)
    }
}
