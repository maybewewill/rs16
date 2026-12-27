//! Operators: arithmetic, comparisons, `in`, items and slices.

use std::cmp::Ordering;
use std::collections::VecDeque;

use crate::ast::{BinOp, CmpOp, UnaryOp};
use crate::builtins::Args;
use crate::error::PyError;
use crate::number::Num;
use crate::run::LONG;
use crate::shared::Keys;
use crate::value::{
    Has, HeapObj, Inner, Kind, NativeObjKind, ObjId, ObjKey, PyInstance, PyKey, PyVal, Same, View,
};
use crate::vm::{Host, KEYS_PER_FUEL, MAX_SEQ_LEN, MAX_STR_LEN, PyVm, Res};

/// How deep lists in lists are compared.
const MOST_LEVELS: usize = 100;
/// How deep a tuple may be as a key.
const DEEPEST_KEY: usize = 100;
/// Letters that are read for one fuel in a text where each may have several bytes.
const LETTERS_PER_FUEL: usize = 64;

/// What a comparison without the plugin's own code finds.
enum Order {
    Is(bool),
    /// Only the methods of the objects can say it.
    Ask,
    /// These two have no order.
    Wrong(String, String),
}

fn names(op: BinOp) -> (&'static str, &'static str, &'static str) {
    match op {
        BinOp::Add => ("__add__", "__radd__", "__iadd__"),
        BinOp::Sub => ("__sub__", "__rsub__", "__isub__"),
        BinOp::Mul => ("__mul__", "__rmul__", "__imul__"),
        BinOp::Div => ("__truediv__", "__rtruediv__", "__itruediv__"),
        BinOp::FloorDiv => ("__floordiv__", "__rfloordiv__", "__ifloordiv__"),
        BinOp::Mod => ("__mod__", "__rmod__", "__imod__"),
        BinOp::Pow => ("__pow__", "__rpow__", "__ipow__"),
        BinOp::LShift => ("__lshift__", "__rlshift__", "__ilshift__"),
        BinOp::RShift => ("__rshift__", "__rrshift__", "__irshift__"),
        BinOp::BitOr => ("__or__", "__ror__", "__ior__"),
        BinOp::BitXor => ("__xor__", "__rxor__", "__ixor__"),
        BinOp::BitAnd => ("__and__", "__rand__", "__iand__"),
        BinOp::MatMul => ("__matmul__", "__rmatmul__", "__imatmul__"),
    }
}

/// The method of a comparison, and the one for the other side.
fn compare_names(op: CmpOp) -> (&'static str, &'static str) {
    match op {
        CmpOp::Eq => ("__eq__", "__eq__"),
        CmpOp::NotEq => ("__ne__", "__ne__"),
        CmpOp::Lt => ("__lt__", "__gt__"),
        CmpOp::LtE => ("__le__", "__ge__"),
        CmpOp::Gt => ("__gt__", "__lt__"),
        _ => ("__ge__", "__le__"),
    }
}

fn fits(op: CmpOp, order: Ordering) -> bool {
    match op {
        CmpOp::Eq => order.is_eq(),
        CmpOp::NotEq => order.is_ne(),
        CmpOp::Lt => order.is_lt(),
        CmpOp::LtE => order.is_le(),
        CmpOp::Gt => order.is_gt(),
        _ => order.is_ge(),
    }
}

/// The part of a sequence that a slice means.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    pub from: i64,
    pub to: i64,
    pub step: i64,
    pub count: usize,
}

impl Part {
    pub(crate) fn places(self) -> impl Iterator<Item = usize> {
        (0..self.count).map(move |n| (self.from + n as i64 * self.step) as usize)
    }
}

pub(crate) fn place_in(at: i64, len: usize) -> Option<usize> {
    let at = if at < 0 {
        at.checked_add(len as i64)?
    } else {
        at
    };
    usize::try_from(at).ok().filter(|at| *at < len)
}

fn key_of_letter(text: &str, at: usize) -> Option<String> {
    match text.is_ascii() {
        true => text.get(at..=at).map(str::to_string),
        false => text.chars().nth(at).map(|c| c.to_string()),
    }
}

/// Whether the bytes `part` are in others. The search in a text takes no longer for a long part.
fn has_bytes(all: &[u8], part: &[u8]) -> bool {
    if part.len() <= 8 {
        return part.is_empty() || all.windows(part.len()).any(|w| w == part);
    }
    let text = |bytes: &[u8]| bytes.iter().map(|b| char::from(*b)).collect::<String>();
    match (std::str::from_utf8(all), std::str::from_utf8(part)) {
        (Ok(all), Ok(part)) => all.contains(part),
        _ => text(all).contains(&text(part)),
    }
}

/// What it costs to look for each of some keys among others.
fn all_looks(some: &[PyKey], keys: &[PyKey]) -> u64 {
    let long = some.iter().filter(|key| key.approx_size() > LONG);
    long.map(|key| looks(key, keys.iter())).sum()
}

/// What it costs to look for a large key, with the keys that differ only somewhere inside.
fn looks<'a>(key: &PyKey, keys: impl Iterator<Item = &'a PyKey>) -> u64 {
    let (all, like) = keys.fold((0, 0), |(all, like), k| {
        (all + 1, like + u64::from(key.is_like(k)))
    });
    all / KEYS_PER_FUEL + like * (key.approx_size() as u64 / 2048 + 1)
}

impl PyVm {
    // Truth

    pub fn is_truthy(&self, value: &PyVal) -> bool {
        match value {
            PyVal::None => false,
            PyVal::Bool(b) => *b,
            PyVal::Int(n) => *n != 0,
            PyVal::Float(x) => *x != 0.0,
            PyVal::Str(text) => !text.is_empty(),
            PyVal::Tuple(items) => !items.is_empty(),
            PyVal::Handle(id) => match self.heap.get(*id) {
                Some(HeapObj::List(items)) => !items.is_empty(),
                Some(HeapObj::Dict(entries)) => !entries.is_empty(),
                Some(HeapObj::Set(items)) => !items.is_empty(),
                Some(HeapObj::FrozenSet(items)) => !items.is_empty(),
                Some(HeapObj::Deque { items, .. }) => !items.is_empty(),
                Some(HeapObj::Bytes(bytes)) => !bytes.is_empty(),
                Some(HeapObj::Range { start, stop, step }) => range_len(*start, *stop, *step) > 0,
                Some(HeapObj::View { dict, .. }) => self.is_truthy(&PyVal::Handle(*dict)),
                Some(HeapObj::Instance(obj)) => match (self.truths.get(id), &obj.inner) {
                    (Some(truth), _) => *truth,
                    (None, Inner::Value(inner)) => self.is_truthy(inner),
                    _ => true,
                },
                _ => true,
            },
        }
    }

    /// The same, asking `__bool__` and `__len__`.
    pub(crate) fn truth(&mut self, value: &PyVal, mut host: Host) -> Res<bool> {
        if let Some(HeapObj::Instance(_) | HeapObj::Class(_)) = self.heap.of(value) {
            let asked = self.call_special(value, "__bool__", Vec::new(), host.as_deref_mut())?;
            if let Some(answer) = asked {
                return match answer {
                    PyVal::Bool(b) => Ok(b),
                    other => {
                        let of = self.type_name(&other);
                        let why = format!("__bool__ should return bool, returned {of}");
                        Err(self.type_err(why))
                    }
                };
            }
            if self.special(value, "__len__").is_some() {
                return Ok(self.len_of(value, host)? > 0);
            }
        }
        Ok(self.is_truthy(value))
    }

    pub(crate) fn len_of(&mut self, value: &PyVal, mut host: Host) -> Res<usize> {
        let answer = self.call_special(value, "__len__", Vec::new(), host.as_deref_mut())?;
        if let Some(answer) = answer {
            let len = self.whole_arg(&answer)?;
            return usize::try_from(len)
                .map_err(|_| self.value_err("__len__() should return >= 0"));
        }
        let value = self.plain(value.clone());
        Ok(match &value {
            PyVal::Str(text) => {
                self.consume_fuel(text.len() as u64 / 4096)?;
                if text.is_ascii() {
                    text.len()
                } else {
                    text.chars().count()
                }
            }
            PyVal::Tuple(items) => items.len(),
            _ => match self.heap.of(&value) {
                Some(HeapObj::List(items)) => items.len(),
                Some(HeapObj::Dict(entries)) => entries.len(),
                Some(HeapObj::Set(items)) => items.len(),
                Some(HeapObj::FrozenSet(items)) => items.len(),
                Some(HeapObj::Deque { items, .. }) => items.len(),
                Some(HeapObj::Bytes(bytes)) => bytes.len(),
                Some(HeapObj::Range { start, stop, step }) => {
                    let len = range_len(*start, *stop, *step);
                    let most = i64::try_from(len).ok();
                    most.and_then(|len| usize::try_from(len).ok())
                        .ok_or_else(|| self.too_long_range())?
                }
                Some(HeapObj::View { dict, .. }) => {
                    return self.len_of(&PyVal::Handle(*dict), host);
                }
                Some(HeapObj::Native(NativeObjKind::Storage)) => {
                    host.map_or(0, |h| h.storage_snapshot_map().len())
                }
                // `len(zip(a, b))` was possible here before they were iterators.
                Some(HeapObj::Iter(_)) => self.settled(&value, host)?.len(),
                _ => {
                    let of = self.type_name(&value);
                    return Err(self.type_err(format!("object of type '{of}' has no len()")));
                }
            },
        })
    }

    fn too_long_range(&self) -> PyError {
        let why = "Python int too large to convert to C ssize_t";
        self.runtime_err("OverflowError", why)
    }

    // Arithmetic

    /// A method of an operator, `None` if there is none or it does not know the other value.
    fn ask_operator(&mut self, a: &PyVal, name: &str, b: &PyVal, host: Host) -> Res<Option<PyVal>> {
        let answer = self.call_special(a, name, vec![b.clone()], host)?;
        Ok(answer.filter(|v| !matches!(self.heap.of(v), Some(HeapObj::NotImplemented))))
    }

    fn may_ask(&self, value: &PyVal) -> bool {
        match self.heap.of(value) {
            Some(HeapObj::Instance(_)) => true,
            Some(HeapObj::Class(class)) => class.meta != self.kind_id(Kind::Type),
            _ => false,
        }
    }

    fn by_methods(
        &mut self,
        (name, other): (&str, &str),
        a: &PyVal,
        b: &PyVal,
        mut host: Host,
    ) -> Res<Option<PyVal>> {
        let (first, second) = (self.class_of(a), self.class_of(b));
        // The class that is derived from the other knows it better.
        let turned = first != second
            && self.is_subclass(second, first)
            && self.special(b, other).is_some()
            && self.class_attr(first, other).map(|f| self.address_of(&f))
                != self.class_attr(second, other).map(|f| self.address_of(&f));
        if turned && let Some(value) = self.ask_operator(b, other, a, host.as_deref_mut())? {
            return Ok(Some(value));
        }
        if let Some(value) = self.ask_operator(a, name, b, host.as_deref_mut())? {
            return Ok(Some(value));
        }
        if !turned && first != second {
            return self.ask_operator(b, other, a, host);
        }
        Ok(None)
    }

    fn address_of(&self, value: &PyVal) -> Option<ObjId> {
        match value {
            PyVal::Handle(id) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn binary(&mut self, op: BinOp, a: PyVal, b: PyVal, host: Host) -> Res {
        self.binary_or(op, a, b, false, host)
    }

    fn binary_or(&mut self, op: BinOp, a: PyVal, b: PyVal, in_place: bool, mut host: Host) -> Res {
        if self.may_ask(&a) || self.may_ask(&b) {
            let (name, other, _) = names(op);
            if let Some(value) = self.by_methods((name, other), &a, &b, host.as_deref_mut())? {
                return Ok(value);
            }
        }
        let texts = (self.type_name(&a), self.type_name(&b));
        let (a, b) = (self.plain(a), self.plain(b));
        if let Some(value) = self.native_binary(op, a.clone(), &b, host)? {
            return Ok(value);
        }
        Err(self.no_operator(op, &a, &b, texts, in_place))
    }

    fn no_operator(
        &self,
        op: BinOp,
        a: &PyVal,
        b: &PyVal,
        (left, right): (String, String),
        in_place: bool,
    ) -> PyError {
        let kinds = (self.kind_of(a), self.kind_of(b));
        let many = |kind| matches!(kind, Kind::Str | Kind::List | Kind::Tuple | Kind::Bytes);
        let why = match op {
            BinOp::Add if kinds.0 == Kind::Bytes => format!("can't concat {right} to bytes"),
            BinOp::Add if many(kinds.0) => {
                format!("can only concatenate {left} (not \"{right}\") to {left}")
            }
            BinOp::Mul if many(kinds.0) => {
                format!("can't multiply sequence by non-int of type '{right}'")
            }
            BinOp::Mul if many(kinds.1) => {
                format!("can't multiply sequence by non-int of type '{left}'")
            }
            _ => {
                let sign = match (op, in_place) {
                    (BinOp::Pow, false) => "** or pow()".to_string(),
                    (_, false) => op.sign().to_string(),
                    (_, true) => format!("{}=", op.sign()),
                };
                format!("unsupported operand type(s) for {sign}: '{left}' and '{right}'")
            }
        };
        self.type_err(why)
    }

    fn too_large_row(&self, count: usize) -> PyError {
        let why = format!("{count} values are more than the most a list can have, {MAX_SEQ_LEN}");
        self.runtime_err("MemoryError", why)
    }

    /// Whether `count` values fit into a list.
    pub(crate) fn may_have(&self, count: usize) -> Res<()> {
        match count > MAX_SEQ_LEN {
            true => Err(self.too_large_row(count)),
            false => Ok(()),
        }
    }

    /// The keys of a set or of what is like one.
    pub(crate) fn keys_of(&self, value: &PyVal) -> Option<Vec<PyKey>> {
        match self.heap.of(value)? {
            HeapObj::Set(items) => Some(items.clone()),
            HeapObj::FrozenSet(items) => Some(items.to_vec()),
            HeapObj::View {
                dict,
                what: View::Keys,
            } => match self.heap.get(*dict) {
                Some(HeapObj::Dict(entries)) => {
                    Some(entries.iter().map(|(k, _)| k.clone()).collect())
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn native_binary(
        &mut self,
        op: BinOp,
        a: PyVal,
        b: &PyVal,
        mut host: Host,
    ) -> Res<Option<PyVal>> {
        if let (PyVal::Bool(x), PyVal::Bool(y)) = (&a, b) {
            match op {
                BinOp::BitAnd => return Ok(Some(PyVal::Bool(x & y))),
                BinOp::BitOr => return Ok(Some(PyVal::Bool(x | y))),
                BinOp::BitXor => return Ok(Some(PyVal::Bool(x ^ y))),
                _ => {}
            }
        }
        if let (Some(x), Some(y)) = (self.num(&a), self.num(b)) {
            return self.arithmetic(op, &x, &y);
        }
        match (op, a) {
            (BinOp::Add, PyVal::Str(mut text)) => {
                let PyVal::Str(more) = b else {
                    return Ok(None);
                };
                if text.len() + more.len() > MAX_STR_LEN {
                    return Err(self.too_long(text.len() + more.len()));
                }
                text.push_str(more);
                self.new_text(text).map(Some)
            }
            (BinOp::Add, PyVal::Tuple(items)) => {
                let PyVal::Tuple(more) = b else {
                    return Ok(None);
                };
                self.may_have(items.len() + more.len())?;
                self.consume_fuel((items.len() + more.len()) as u64 / 16)?;
                self.check_memory_budget(items.bytes() + more.bytes())?;
                let items = [&items[..], &more[..]].concat();
                self.new_tuple(items).map(Some)
            }
            (BinOp::Mod, PyVal::Str(text)) => {
                let text = self.percent(&text, b, host)?;
                self.new_text(text).map(Some)
            }
            (BinOp::Mul, a) => {
                let sequence = |vm: &Self, v: &PyVal| {
                    matches!(
                        vm.kind_of(v),
                        Kind::Str | Kind::Tuple | Kind::List | Kind::Bytes | Kind::Deque
                    )
                };
                let asked = match (sequence(self, &a), sequence(self, b)) {
                    (true, false) => self
                        .asked_index(b, host.as_deref_mut())?
                        .map(|n| (a.clone(), n)),
                    (false, true) => self
                        .asked_index(&a, host.as_deref_mut())?
                        .map(|n| (b.clone(), n)),
                    _ => None,
                };
                if let Some((of, times)) = asked {
                    return self
                        .repeated(of, self.whole_arg(&times)?.max(0) as usize)
                        .map(Some);
                }
                let (of, times) = match (sequence(self, &a), sequence(self, b)) {
                    (true, false) => (a, self.index_of(b)),
                    (false, true) => (b.clone(), self.index_of(&a)),
                    _ => return Ok(None),
                };
                match times {
                    Some(times) => self.repeated(of, times.max(0) as usize).map(Some),
                    None => Ok(None),
                }
            }
            (BinOp::BitOr, a) if self.type_op(op, &a, b)?.is_some() => self.type_op(op, &a, b),
            (_, PyVal::Handle(id)) => self.binary_objects(op, id, b, host.take()),
            _ => Ok(None),
        }
    }

    fn repeated(&mut self, of: PyVal, times: usize) -> Res {
        // The copies are counted before they are made: a text in them can be long.
        let all = |vm: &mut Self, items: &mut dyn Iterator<Item = &PyVal>| -> Res<()> {
            let (len, bytes) = items.fold((0, 0), |(n, bytes), v| (n + 1, bytes + v.approx_size()));
            let count = usize::saturating_mul(len, times);
            vm.may_have(count)?;
            vm.check_memory_budget(usize::saturating_mul(bytes, times))?;
            vm.consume_fuel(count as u64 / 16)
        };
        match of {
            PyVal::Str(text) => {
                let bytes = text.len().saturating_mul(times);
                if bytes > MAX_STR_LEN {
                    return Err(self.too_long(bytes));
                }
                self.new_text(text.repeat(times))
            }
            PyVal::Tuple(items) => {
                all(self, &mut items.iter())?;
                self.new_tuple(many(&items, times))
            }
            other => match self.heap.of(&other) {
                Some(HeapObj::List(items)) => {
                    let items = items.clone();
                    all(self, &mut items.iter())?;
                    self.new_list(many(&items, times))
                }
                Some(HeapObj::Bytes(bytes)) => {
                    let bytes = bytes.clone();
                    let len = bytes.len().saturating_mul(times);
                    if len > MAX_STR_LEN {
                        return Err(self.too_long(len));
                    }
                    self.new_obj(HeapObj::Bytes(bytes.repeat(times).into()))
                }
                Some(HeapObj::Deque { items, most, .. }) => {
                    let (items, most) = (items.clone(), *most);
                    all(self, &mut items.iter())?;
                    let items: Vec<PyVal> = many(&Vec::from(items), times);
                    self.new_deque(items, most)
                }
                _ => Err(self.type_err("this cannot be repeated")),
            },
        }
    }

    /// A deque with the last `most` of these values.
    pub(crate) fn new_deque(&mut self, items: Vec<PyVal>, most: Option<usize>) -> Res {
        let mut items = VecDeque::from(items);
        if let Some(most) = most {
            let gone = items.len().saturating_sub(most);
            items.drain(..gone);
        }
        self.new_obj(HeapObj::Deque {
            items,
            most,
            changes: 0,
        })
    }

    fn binary_objects(&mut self, op: BinOp, a: ObjId, b: &PyVal, host: Host) -> Res<Option<PyVal>> {
        let left = PyVal::Handle(a);
        match (op, self.heap.get(a), self.heap.of(b)) {
            (BinOp::Add, Some(HeapObj::List(x)), Some(HeapObj::List(y))) => {
                self.may_have(x.len() + y.len())?;
                let steps = (x.len() + y.len()) as u64 / 16;
                self.check_memory_budget((x.len() + y.len()) * 24)?;
                let items = [&x[..], &y[..]].concat();
                self.consume_fuel(steps)?;
                self.new_list(items).map(Some)
            }
            (BinOp::Add, Some(HeapObj::Bytes(x)), Some(HeapObj::Bytes(y))) => {
                let bytes = [&x[..], &y[..]].concat();
                if bytes.len() > MAX_STR_LEN {
                    return Err(self.too_long(bytes.len()));
                }
                self.new_obj(HeapObj::Bytes(bytes.into())).map(Some)
            }
            (
                BinOp::Add,
                Some(HeapObj::Deque { items: x, most, .. }),
                Some(HeapObj::Deque { items: y, .. }),
            ) => {
                self.may_have(x.len() + y.len())?;
                let items = x.iter().chain(y).cloned().collect();
                let most = *most;
                self.new_deque(items, most).map(Some)
            }
            (BinOp::BitOr, Some(HeapObj::Dict(x)), Some(HeapObj::Dict(_))) => {
                let entries = x.clone();
                let dict = self.new_dict(entries)?;
                self.merge(&dict, b, host)?;
                Ok(Some(dict))
            }
            (BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor | BinOp::Sub, ..) => {
                let frozen = self.kind_of(&left) == Kind::FrozenSet;
                let view = |vm: &Self, v: &PyVal| matches!(vm.kind_of(v), Kind::Keys | Kind::Items);
                let set = |vm: &Self, v: &PyVal| {
                    matches!(vm.kind_of(v), Kind::Set | Kind::FrozenSet) || view(vm, v)
                };
                let views = view(self, &left) || view(self, b);
                if !set(self, &left) || !(set(self, b) || views) {
                    return Ok(None);
                }
                let mut host = host;
                let x = self.collect_keys(&left, host.as_deref_mut())?;
                let y = self.collect_keys(b, host.as_deref_mut())?;
                let keys = self.combine(op, x, y, host)?;
                self.new_obj(match frozen {
                    true => HeapObj::FrozenSet(Keys::members(keys)),
                    false => HeapObj::Set(keys),
                })
                .map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Two sets as one.
    pub(crate) fn combine(
        &mut self,
        op: BinOp,
        a: Vec<PyKey>,
        b: Vec<PyKey>,
        mut host: Host,
    ) -> Res<Vec<PyKey>> {
        self.pay_lookups(a.len(), b.len())?;
        self.consume_fuel((a.len() + b.len()) as u64 / 16)?;
        let mut out = Vec::new();
        match op {
            BinOp::BitOr => {
                out = a;
                let own = out.len();
                for key in b {
                    if self
                        .find_key(&out[..own], &key, host.as_deref_mut())?
                        .is_none()
                    {
                        out.push(key);
                    }
                }
                self.may_have(out.len())?;
            }
            BinOp::BitAnd => {
                for key in a {
                    if self.find_key(&b, &key, host.as_deref_mut())?.is_some() {
                        out.push(key);
                    }
                }
            }
            _ => {
                for key in &a {
                    if self.find_key(&b, key, host.as_deref_mut())?.is_none() {
                        out.push(key.clone());
                    }
                }
                if op == BinOp::BitXor {
                    for key in &b {
                        if self.find_key(&a, key, host.as_deref_mut())?.is_none() {
                            out.push(key.clone());
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn in_place(&mut self, op: BinOp, a: PyVal, b: PyVal, mut host: Host) -> Res {
        if self.may_ask(&a) {
            let (_, _, name) = names(op);
            if let Some(value) = self.ask_operator(&a, name, &b, host.as_deref_mut())? {
                return Ok(value);
            }
        }
        let inner = self.plain(a.clone());
        if let PyVal::Handle(id) = inner {
            let other = self.plain(b.clone());
            match (op, self.heap.get(id)) {
                (BinOp::Add, Some(HeapObj::List(_) | HeapObj::Deque { .. })) => {
                    self.extend(id, &b, host)?;
                    return Ok(a);
                }
                (BinOp::Mul, Some(HeapObj::List(_))) if self.index_of(&other).is_some() => {
                    let times = self.index_of(&other).unwrap_or(0).max(0) as usize;
                    let new = self.repeated(inner, times)?;
                    let items = self.to_vec(&new)?;
                    self.put_items(id, items)?;
                    return Ok(a);
                }
                (BinOp::BitOr, Some(HeapObj::Dict(_))) => {
                    self.merge(&inner, &b, host)?;
                    return Ok(a);
                }
                (
                    BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor | BinOp::Sub,
                    Some(HeapObj::Set(keys)),
                ) if self.keys_of(&other).is_some() => {
                    let keys = keys.clone();
                    let more = self.keys_of(&other).unwrap_or_default();
                    let keys = self.combine(op, keys, more, host)?;
                    self.put_keys(id, keys)?;
                    return Ok(a);
                }
                _ => {}
            }
        }
        self.binary_or(op, a, b, true, host)
    }

    /// New values for a list that is there.
    pub(crate) fn put_items(&mut self, id: ObjId, new: Vec<PyVal>) -> Res<()> {
        let size = |items: &[PyVal]| items.iter().map(PyVal::approx_size).sum::<usize>();
        let added = size(&new);
        let old = match self.heap.get_mut(id) {
            Some(HeapObj::List(items)) => std::mem::replace(items, new),
            _ => return Ok(()),
        };
        self.heap.shrink(size(&old));
        self.grow(added)
    }

    pub(crate) fn put_keys(&mut self, id: ObjId, new: Vec<PyKey>) -> Res<()> {
        let size = |items: &[PyKey]| items.iter().map(PyKey::approx_size).sum::<usize>();
        let added = size(&new);
        let old = match self.heap.get_mut(id) {
            Some(HeapObj::Set(items)) => std::mem::replace(items, new),
            _ => return Ok(()),
        };
        self.heap.shrink(size(&old));
        self.grow(added)
    }

    /// `list.extend`, `deque.extend`.
    pub(crate) fn extend(&mut self, id: ObjId, more: &PyVal, host: Host) -> Res<()> {
        let items = self.collect_items(more, host)?;
        let there = match self.heap.get(id) {
            Some(HeapObj::List(own)) => own.len(),
            _ => 0,
        };
        self.may_have(there + items.len())?;
        self.grow(items.iter().map(PyVal::approx_size).sum())?;
        match self.heap.get_mut(id) {
            Some(HeapObj::List(own)) => own.extend(items),
            Some(HeapObj::Deque {
                items: own,
                most,
                changes,
            }) => {
                *changes = changes.wrapping_add(1);
                own.extend(items);
                let gone = most.map_or(0, |most| own.len().saturating_sub(most));
                own.drain(..gone);
            }
            _ => {}
        }
        Ok(())
    }

    /// `dict.update` with one value.
    pub(crate) fn merge(&mut self, dict: &PyVal, more: &PyVal, mut host: Host) -> Res<()> {
        let special =
            self.special(more, "keys").is_some() || self.special(more, "__getitem__").is_some();
        let other = self.plain(more.clone());
        if let (Some(HeapObj::Dict(entries)), false) = (self.heap.of(&other), special) {
            let entries = entries.clone();
            self.consume_fuel(entries.len() as u64 / 16)?;
            for (key, value) in entries {
                self.put_key(dict, key, value, host.as_deref_mut())?;
            }
            return Ok(());
        }
        if let Some(keys) = self.try_attr(more, "keys", host.as_deref_mut())? {
            let keys = self.call(&keys, Args::default(), host.as_deref_mut())?;
            for key in self.collect_items(&keys, host.as_deref_mut())? {
                let value = self.get_item(more, &key, host.as_deref_mut())?;
                self.set_item(dict, key, value, host.as_deref_mut())?;
            }
            return Ok(());
        }
        for (at, pair) in self
            .collect_items(more, host.as_deref_mut())?
            .iter()
            .enumerate()
        {
            let pair = match self.collect_items(pair, host.as_deref_mut()) {
                Err(error) if error.exception_kind() == "TypeError" => {
                    return Err(self.type_err("object is not iterable"));
                }
                other => other?,
            };
            let [key, value] = &pair[..] else {
                let len = pair.len();
                return Err(self.value_err(format!(
                    "dictionary update sequence element #{at} has length {len}; 2 is required"
                )));
            };
            self.set_item(dict, key.clone(), value.clone(), host.as_deref_mut())?;
        }
        Ok(())
    }

    pub(crate) fn unary(&mut self, op: UnaryOp, value: PyVal, host: Host) -> Res {
        if op == UnaryOp::Not {
            return Ok(PyVal::Bool(!self.truth(&value, host)?));
        }
        let name = match op {
            UnaryOp::Neg => "__neg__",
            UnaryOp::Pos => "__pos__",
            _ => "__invert__",
        };
        if self.may_ask(&value)
            && let Some(value) = self.call_special(&value, name, Vec::new(), host)?
        {
            return Ok(value);
        }
        Ok(match (op, self.num(&value)) {
            (UnaryOp::Neg, Some(Num::Float(x))) => PyVal::Float(-x),
            (UnaryOp::Pos, Some(Num::Float(x))) => PyVal::Float(x),
            (UnaryOp::Neg, Some(Num::Int(n))) if n != i64::MIN => PyVal::Int(-n),
            (UnaryOp::Pos, Some(Num::Int(n))) => PyVal::Int(n),
            (UnaryOp::BitNot, Some(Num::Int(n))) => PyVal::Int(!n),
            (_, Some(n @ (Num::Int(_) | Num::Big(_)))) => {
                let n = n.big().unwrap_or_default();
                self.new_int(match op {
                    UnaryOp::Neg => n.neg(),
                    UnaryOp::Pos => n,
                    _ => n.neg().sub(&crate::bigint::BigInt::from_i64(1)),
                })?
            }
            _ => {
                let sign = match op {
                    UnaryOp::Neg => '-',
                    UnaryOp::Pos => '+',
                    _ => '~',
                };
                let of = self.type_name(&value);
                return Err(self.type_err(format!("bad operand type for unary {sign}: '{of}'")));
            }
        })
    }

    // Comparisons

    pub(crate) fn compare(&mut self, op: CmpOp, a: &PyVal, b: &PyVal, host: Host) -> Res {
        if matches!(op, CmpOp::Is | CmpOp::IsNot) && !matches!(a, PyVal::Handle(_)) {
            let bytes = a.approx_size().min(b.approx_size());
            self.consume_fuel(bytes as u64 / 2048)?;
        }
        Ok(match op {
            CmpOp::Is => PyVal::Bool(self.is_same(a, b)),
            CmpOp::IsNot => PyVal::Bool(!self.is_same(a, b)),
            CmpOp::In => PyVal::Bool(self.contains(b, a, host)?),
            CmpOp::NotIn => PyVal::Bool(!self.contains(b, a, host)?),
            _ => return self.rich(op, a, b, 0, host),
        })
    }

    /// `a is b`. Numbers and texts have no place in memory here: the same value is the same one.
    pub(crate) fn is_same(&self, a: &PyVal, b: &PyVal) -> bool {
        match (a, b) {
            (PyVal::None, PyVal::None) => true,
            (PyVal::Bool(a), PyVal::Bool(b)) => a == b,
            (PyVal::Int(a), PyVal::Int(b)) => a == b,
            (PyVal::Float(a), PyVal::Float(b)) => a.to_bits() == b.to_bits(),
            (PyVal::Str(a), PyVal::Str(b)) => a == b,
            (PyVal::Tuple(a), PyVal::Tuple(b)) => {
                a.is(b) || a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.is_same(a, b))
            }
            (PyVal::Handle(a), PyVal::Handle(b)) => {
                a == b
                    || match (self.heap.get(*a), self.heap.get(*b)) {
                        (Some(HeapObj::Native(a)), Some(HeapObj::Native(b))) => same_game(a, b),
                        (Some(HeapObj::BigInt(a)), Some(HeapObj::BigInt(b))) => a == b,
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    /// Whether two values are equal as members of a list are: the same object always is.
    pub(crate) fn equal(&mut self, a: &PyVal, b: &PyVal, mut host: Host) -> Res<bool> {
        let found = self.equal_at(a, b, 0);
        self.pay_compared()?;
        match found {
            Some(equal) => Ok(equal),
            None => {
                let answer = self.rich(CmpOp::Eq, a, b, 0, host.as_deref_mut())?;
                self.truth(&answer, host)
            }
        }
    }

    fn asks_eq(&self, obj: &PyInstance) -> bool {
        self.class(obj.class_id)
            .is_none_or(|c| c.has & Has::EQ != 0)
    }

    /// `None` if a method of the plugin has to say it. Lists that contain themselves would be
    /// compared until the stack is gone, and lists that hold the same list twice on each level
    /// for years: what gives up counts as unequal, which also ends all that led to it.
    fn equal_at(&self, a: &PyVal, b: &PyVal, deep: usize) -> Option<bool> {
        if deep > MOST_LEVELS {
            self.give_up();
        }
        if !self.step(1) {
            return Some(false);
        }
        let all = |a: &mut dyn Iterator<Item = &PyVal>, b: &mut dyn Iterator<Item = &PyVal>| {
            for (a, b) in a.zip(b) {
                match self.equal_at(a, b, deep + 1) {
                    Some(true) => {}
                    other => return other,
                }
            }
            Some(true)
        };
        let (x, y) = match (a, b) {
            (PyVal::None, PyVal::None) => return Some(true),
            (PyVal::Int(a), PyVal::Int(b)) => return Some(a == b),
            // In a list the same `nan` is equal to itself.
            (PyVal::Float(a), PyVal::Float(b)) if deep > 0 && a.to_bits() == b.to_bits() => {
                return Some(true);
            }
            (PyVal::Str(a), PyVal::Str(b)) => {
                return Some(
                    a.len() == b.len() && self.step(a.len() as u64 / KEYS_PER_FUEL) && a == b,
                );
            }
            (PyVal::Tuple(a), PyVal::Tuple(b)) => {
                if a.is(b) {
                    return Some(true);
                }
                if a.len() != b.len() {
                    return Some(false);
                }
                return all(&mut a.iter(), &mut b.iter());
            }
            (PyVal::Handle(a), PyVal::Handle(b)) if a == b => return Some(true),
            _ => (self.heap.of(a), self.heap.of(b)),
        };
        for (one, other) in [(x, b), (y, a)] {
            if let Some(HeapObj::Instance(obj)) = one {
                if self.asks_eq(obj) {
                    return None;
                }
                return match &obj.inner {
                    Inner::Value(inner) => self.equal_at(inner, other, deep + 1),
                    _ => match self.heap.of(other) {
                        Some(HeapObj::Instance(other)) if self.asks_eq(other) => None,
                        _ => Some(false),
                    },
                };
            }
            if let Some(HeapObj::Class(class)) = one
                && class.meta != self.kind_id(Kind::Type)
                && self
                    .class_attr(class.meta, "__eq__")
                    .is_some_and(|f| matches!(self.heap.of(&f), Some(HeapObj::Function(_))))
            {
                return None;
            }
        }
        if let (Some(a), Some(b)) = (self.num(a), self.num(b)) {
            return Some(a.order(&b) == Some(Ordering::Equal));
        }
        let (Some(x), Some(y)) = (x, y) else {
            return Some(false);
        };
        let keys = |a: &[PyKey], b: &[PyKey]| {
            if a.len() != b.len() {
                return Some(false);
            }
            if !self.step(a.len() as u64 * b.len() as u64 / KEYS_PER_FUEL)
                || !self.step(all_looks(a, b))
            {
                return Some(false);
            }
            if a.iter().chain(b).any(PyKey::asks) {
                return None;
            }
            Some(a.iter().all(|k| b.contains(k)))
        };
        Some(match (x, y) {
            (HeapObj::List(a), HeapObj::List(b)) => {
                if a.len() != b.len() {
                    return Some(false);
                }
                return all(&mut a.iter(), &mut b.iter());
            }
            (HeapObj::Deque { items: a, .. }, HeapObj::Deque { items: b, .. }) => {
                if a.len() != b.len() {
                    return Some(false);
                }
                return all(&mut a.iter(), &mut b.iter());
            }
            (HeapObj::Dict(a), HeapObj::Dict(b)) => {
                if a.len() != b.len() {
                    return Some(false);
                }
                if !self.step(a.len() as u64 * b.len() as u64 / KEYS_PER_FUEL) {
                    return Some(false);
                }
                if a.iter().chain(b).any(|(k, _)| k.asks()) {
                    return None;
                }
                for (at, (key, value)) in a.iter().enumerate() {
                    // Mostly they came in the same order.
                    if key.approx_size() > LONG && !self.step(looks(key, b.iter().map(|(k, _)| k)))
                    {
                        return Some(false);
                    }
                    let there = match &b[at] {
                        (k, v) if k == key => Some(v),
                        _ => b.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                    };
                    let Some(other) = there else {
                        return Some(false);
                    };
                    match self.equal_at(value, other, deep + 1) {
                        Some(true) => {}
                        other => return other,
                    }
                }
                true
            }
            (HeapObj::FrozenSet(a), HeapObj::FrozenSet(b)) if a.is(b) => true,
            (HeapObj::Set(_) | HeapObj::FrozenSet(_), HeapObj::Set(_) | HeapObj::FrozenSet(_)) => {
                return keys(x.members().unwrap_or(&[]), y.members().unwrap_or(&[]));
            }
            (HeapObj::View { .. }, _) | (_, HeapObj::View { .. }) => {
                match (self.keys_of(a), self.keys_of(b)) {
                    (Some(a), Some(b)) => return keys(&a, &b),
                    _ => return None,
                }
            }
            (HeapObj::Bytes(a), HeapObj::Bytes(b)) => {
                std::sync::Arc::ptr_eq(a, b)
                    || a.len() == b.len() && self.step(a.len() as u64 / 512) && a == b
            }
            (
                HeapObj::Range { start, stop, step },
                HeapObj::Range {
                    start: b,
                    stop: end,
                    step: by,
                },
            ) => {
                let len = range_len(*start, *stop, *step);
                len == range_len(*b, *end, *by)
                    && (len == 0 || start == b && (len == 1 || step == by))
            }
            (HeapObj::Slice(a), HeapObj::Slice(b)) => return all(&mut a.iter(), &mut b.iter()),
            (
                HeapObj::BoundMethod { receiver, func },
                HeapObj::BoundMethod {
                    receiver: other,
                    func: by,
                },
            ) => self.is_same(receiver, other) && self.is_same(func, by),
            (
                HeapObj::BoundBuiltin { receiver, native },
                HeapObj::BoundBuiltin {
                    receiver: other,
                    native: by,
                },
            ) => self.is_same(receiver, other) && std::ptr::eq(*native, *by),
            (
                HeapObj::BoundNativeMethod { receiver, method },
                HeapObj::BoundNativeMethod {
                    receiver: other,
                    method: by,
                },
            ) => self.is_same(receiver, other) && method == by,
            (HeapObj::NativeFn(a), HeapObj::NativeFn(b)) => a == b,
            (HeapObj::Alias(a), HeapObj::Alias(b)) => a.text == b.text,
            (HeapObj::Native(a), HeapObj::Native(b)) => same_game(a, b),
            _ => false,
        })
    }

    /// `==`, `<` and the others.
    fn rich(&mut self, op: CmpOp, a: &PyVal, b: &PyVal, deep: usize, mut host: Host) -> Res {
        if deep > MOST_LEVELS {
            self.give_up();
            self.pay_compared()?;
        }
        if self.may_ask(a) || self.may_ask(b) {
            let own = compare_names(op);
            if let Some(value) = self.by_methods_of(own, a, b, host.as_deref_mut())? {
                return Ok(value);
            }
            if op == CmpOp::NotEq
                && let Some(value) =
                    self.by_methods_of(("__eq__", "__eq__"), a, b, host.as_deref_mut())?
            {
                return Ok(PyVal::Bool(!self.truth(&value, host)?));
            }
            // They have no order or equality of their own.
            let (x, y) = (self.plain(a.clone()), self.plain(b.clone()));
            let inner = |vm: &Self, old: &PyVal, new: &PyVal| vm.is_same(old, new);
            if !inner(self, a, &x) || !inner(self, b, &y) {
                return match self.rich(op, &x, &y, deep + 1, host) {
                    Err(error) if error.exception_kind() == "TypeError" => {
                        Err(self.no_order(op, self.type_name(a), self.type_name(b)))
                    }
                    other => other,
                };
            }
            if matches!(op, CmpOp::Eq | CmpOp::NotEq) {
                return Ok(PyVal::Bool(self.is_same(a, b) == (op == CmpOp::Eq)));
            }
            return Err(self.no_order(op, self.type_name(a), self.type_name(b)));
        }
        if matches!(op, CmpOp::Eq | CmpOp::NotEq) {
            // A value that is not equal to itself (`nan`) is the same object in a list.
            let found = match (a, b) {
                (PyVal::Float(x), PyVal::Float(y)) => Some(x == y),
                _ => self.equal_at(a, b, deep),
            };
            self.pay_compared()?;
            let equal = match found {
                Some(equal) => equal,
                None => self.equal_slowly(a, b, deep, host)?,
            };
            return Ok(PyVal::Bool(equal == (op == CmpOp::Eq)));
        }
        let found = self.order_at(op, a, b, deep);
        self.pay_compared()?;
        match found {
            Order::Is(yes) => Ok(PyVal::Bool(yes)),
            Order::Wrong(a, b) => Err(self.no_order(op, a, b)),
            Order::Ask => self.order_slowly(op, a, b, deep, host),
        }
    }

    fn no_order(&self, op: CmpOp, a: String, b: String) -> PyError {
        let sign = op.sign();
        self.type_err(format!(
            "'{sign}' not supported between instances of '{a}' and '{b}'"
        ))
    }

    fn by_methods_of(
        &mut self,
        (name, other): (&str, &str),
        a: &PyVal,
        b: &PyVal,
        mut host: Host,
    ) -> Res<Option<PyVal>> {
        let (first, second) = (self.class_of(a), self.class_of(b));
        let turned = first != second && self.is_subclass(second, first);
        let sides = match turned {
            true => [(b, other, a), (a, name, b)],
            false => [(a, name, b), (b, other, a)],
        };
        for (one, name, with) in sides {
            if let Some(value) = self.ask_operator(one, name, with, host.as_deref_mut())? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    /// The members of two sequences of the same kind.
    fn pair_of(&mut self, a: &PyVal, b: &PyVal) -> Res<Option<(Vec<PyVal>, Vec<PyVal>)>> {
        let kinds = (self.kind_of(a), self.kind_of(b));
        let many = matches!(kinds.0, Kind::List | Kind::Tuple | Kind::Deque);
        if !many || kinds.0 != kinds.1 {
            return Ok(None);
        }
        let (a, b) = (self.to_vec(a)?, self.to_vec(b)?);
        self.consume_fuel((a.len() + b.len()) as u64 / 16)?;
        Ok(Some((a, b)))
    }

    /// Whether two members of a list are equal, with their methods.
    fn members(&mut self, a: &PyVal, b: &PyVal, deep: usize, mut host: Host) -> Res<bool> {
        if self.is_same(a, b) {
            return Ok(true);
        }
        let answer = self.rich(CmpOp::Eq, a, b, deep + 1, host.as_deref_mut())?;
        self.truth(&answer, host)
    }

    fn equal_slowly(&mut self, a: &PyVal, b: &PyVal, deep: usize, mut host: Host) -> Res<bool> {
        if let Some((a, b)) = self.pair_of(a, b)? {
            for (a, b) in a.iter().zip(&b) {
                self.consume_fuel(1)?;
                if !self.members(a, b, deep, host.as_deref_mut())? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        if let (Some(HeapObj::Dict(x)), Some(HeapObj::Dict(y))) = (self.heap.of(a), self.heap.of(b))
        {
            let (x, y) = (x.clone(), y.clone());
            let keys: Vec<PyKey> = y.iter().map(|(k, _)| k.clone()).collect();
            self.pay_lookups(x.len(), y.len())?;
            for (key, value) in &x {
                self.consume_fuel(1)?;
                let Some(at) = self.find_key(&keys, key, host.as_deref_mut())? else {
                    return Ok(false);
                };
                if !self.members(value, &y[at].1, deep, host.as_deref_mut())? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        if !self.is_like_set(a) || !self.is_like_set(b) {
            return Ok(false);
        }
        if self.kind_of(a) == Kind::Items || self.kind_of(b) == Kind::Items {
            return Ok(
                self.len_of(a, None)? == self.len_of(b, None)? && self.is_within(a, b, host)?
            );
        }
        let x = self.collect_keys(a, host.as_deref_mut())?;
        let y = self.collect_keys(b, host.as_deref_mut())?;
        Ok(x.len() == y.len() && self.combine(BinOp::Sub, x, y, host)?.is_empty())
    }

    fn is_like_set(&self, value: &PyVal) -> bool {
        matches!(
            self.kind_of(value),
            Kind::Set | Kind::FrozenSet | Kind::Keys | Kind::Items
        )
    }

    /// Whether all of `a` is in `b`: the items of a dict may hold what has no hash.
    fn is_within(&mut self, a: &PyVal, b: &PyVal, mut host: Host) -> Res<bool> {
        for item in self.collect_items(a, host.as_deref_mut())? {
            self.consume_fuel(1)?;
            if !self.nested_by(4, |vm| vm.contains(b, &item, host.as_deref_mut()))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn order_at(&self, op: CmpOp, a: &PyVal, b: &PyVal, deep: usize) -> Order {
        if deep > MOST_LEVELS {
            self.give_up();
        }
        if !self.step(1) {
            return Order::Is(false);
        }
        if let (PyVal::Str(a), PyVal::Str(b)) = (a, b) {
            self.step(a.len().min(b.len()) as u64 / KEYS_PER_FUEL);
            return Order::Is(fits(op, a.cmp(b)));
        }
        if let (Some(x), Some(y)) = (self.num(a), self.num(b)) {
            return Order::Is(x.order(&y).is_some_and(|order| fits(op, order)));
        }
        let wrong = || Order::Wrong(self.type_name(a), self.type_name(b));
        let row = |x: &mut dyn ExactSizeIterator<Item = &PyVal>,
                   y: &mut dyn ExactSizeIterator<Item = &PyVal>| {
            let lens = x.len().cmp(&y.len());
            for (a, b) in x.zip(y) {
                match self.equal_at(a, b, deep + 1) {
                    Some(true) => {}
                    Some(false) => return self.order_at(op, a, b, deep + 1),
                    None => return Order::Ask,
                }
            }
            Order::Is(fits(op, lens))
        };
        if let (PyVal::Tuple(a), PyVal::Tuple(b)) = (a, b) {
            return row(&mut a.iter(), &mut b.iter());
        }
        match (self.heap.of(a), self.heap.of(b)) {
            (Some(HeapObj::Instance(_)), _) | (_, Some(HeapObj::Instance(_))) => Order::Ask,
            (Some(HeapObj::List(a)), Some(HeapObj::List(b))) => row(&mut a.iter(), &mut b.iter()),
            (Some(HeapObj::Deque { items: a, .. }), Some(HeapObj::Deque { items: b, .. })) => {
                row(&mut a.iter(), &mut b.iter())
            }
            (Some(HeapObj::Bytes(a)), Some(HeapObj::Bytes(b))) => {
                self.step(a.len().min(b.len()) as u64 / KEYS_PER_FUEL);
                Order::Is(fits(op, a.cmp(b)))
            }
            _ => match (self.keys_of(a), self.keys_of(b)) {
                (Some(x), Some(y)) => {
                    if !self.step(x.len() as u64 * y.len() as u64 / KEYS_PER_FUEL)
                        || !self.step(all_looks(&x, &y))
                    {
                        return Order::Is(false);
                    }
                    if x.iter().chain(&y).any(PyKey::asks) {
                        return Order::Ask;
                    }
                    let within = |a: &[PyKey], b: &[PyKey]| a.iter().all(|k| b.contains(k));
                    Order::Is(match op {
                        CmpOp::Lt => x.len() < y.len() && within(&x, &y),
                        CmpOp::LtE => within(&x, &y),
                        CmpOp::Gt => x.len() > y.len() && within(&y, &x),
                        _ => within(&y, &x),
                    })
                }
                _ if self.is_like_set(a) && self.is_like_set(b) => Order::Ask,
                _ => wrong(),
            },
        }
    }

    fn order_slowly(
        &mut self,
        op: CmpOp,
        a: &PyVal,
        b: &PyVal,
        deep: usize,
        mut host: Host,
    ) -> Res {
        if let Some((a, b)) = self.pair_of(a, b)? {
            for (a, b) in a.iter().zip(&b) {
                self.consume_fuel(1)?;
                if !self.members(a, b, deep, host.as_deref_mut())? {
                    return self.rich(op, a, b, deep + 1, host);
                }
            }
            return Ok(PyVal::Bool(fits(op, a.len().cmp(&b.len()))));
        }
        if self.kind_of(a) == Kind::Items || self.kind_of(b) == Kind::Items {
            let lens = self.len_of(a, None)?.cmp(&self.len_of(b, None)?);
            let (inner, outer) = match op {
                CmpOp::Lt | CmpOp::LtE => (a, b),
                _ => (b, a),
            };
            let fine = fits(op, lens) && self.is_within(inner, outer, host)?;
            return Ok(PyVal::Bool(fine));
        }
        if let (Some(x), Some(y)) = (self.keys_of(a), self.keys_of(b)) {
            let (lens, less) = (x.len().cmp(&y.len()), matches!(op, CmpOp::Lt | CmpOp::LtE));
            let (inner, outer) = if less { (x, y) } else { (y, x) };
            let within = self.combine(BinOp::Sub, inner, outer, host)?.is_empty();
            let strict = matches!(op, CmpOp::Lt | CmpOp::Gt);
            return Ok(PyVal::Bool(within && !(strict && lens.is_eq())));
        }
        Err(self.no_order(op, self.type_name(a), self.type_name(b)))
    }

    /// `a < b` or another comparison as an answer.
    pub(crate) fn is_ordered(
        &mut self,
        op: CmpOp,
        a: &PyVal,
        b: &PyVal,
        mut host: Host,
    ) -> Res<bool> {
        match self.rich(op, a, b, 0, host.as_deref_mut())? {
            PyVal::Bool(b) => Ok(b),
            other => self.truth(&other, host),
        }
    }

    /// `a < b`, for sorting.
    pub(crate) fn less(&mut self, a: &PyVal, b: &PyVal, host: Host) -> Res<bool> {
        self.is_ordered(CmpOp::Lt, a, b, host)
    }

    // Keys

    pub(crate) fn no_hash(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!("unhashable type: '{of}'"))
    }

    /// The value as a key of a dict or a member of a set.
    pub(crate) fn key_of(&mut self, value: &PyVal, host: Host) -> Res<PyKey> {
        self.key_at(value, 0, host)
    }

    fn key_at(&mut self, value: &PyVal, deep: usize, mut host: Host) -> Res<PyKey> {
        if deep > DEEPEST_KEY {
            return Err(self.value_err("the tuple is too deeply nested for a key"));
        }
        let id = match value {
            PyVal::None => return Ok(PyKey::None),
            PyVal::Bool(b) => return Ok(PyKey::Bool(*b)),
            PyVal::Int(n) => return Ok(PyKey::Int(*n)),
            PyVal::Float(x) => {
                let whole = x.fract() == 0.0 && *x >= i64::MIN as f64 && *x < i64::MAX as f64;
                return Ok(match whole {
                    true => PyKey::Whole(*x as i64),
                    false => PyKey::FloatBits(x.to_bits()),
                });
            }
            PyVal::Str(text) => return Ok(PyKey::Str(text.clone())),
            PyVal::Tuple(items) => {
                self.consume_fuel(items.len() as u64 / 16)?;
                let mut keys = Vec::with_capacity(items.len());
                for item in items {
                    keys.push(self.key_at(item, deep + 1, host.as_deref_mut())?);
                }
                return Ok(PyKey::Tuple(Keys::row(keys)));
            }
            PyVal::Handle(id) => *id,
        };
        let same = match self.heap.get(id) {
            Some(
                HeapObj::List(_)
                | HeapObj::Dict(_)
                | HeapObj::Set(_)
                | HeapObj::Deque { .. }
                | HeapObj::View { .. },
            ) => return Err(self.no_hash(value)),
            Some(HeapObj::Native(NativeObjKind::Player(slot))) => Same::Player(*slot),
            Some(HeapObj::Native(NativeObjKind::Entity(entity))) => Same::Entity(*entity),
            Some(HeapObj::Native(NativeObjKind::Weapon { slot, id })) => {
                Same::Bytes(format!("\0weapon {slot} {id}").into_bytes().into())
            }
            Some(HeapObj::Native(NativeObjKind::Cvar { name, .. })) => {
                Same::Bytes(format!("\0cvar {name}").into_bytes().into())
            }
            Some(HeapObj::Native(NativeObjKind::Made { class, key })) => {
                Same::Bytes(format!("\0{class} {key:?}").into_bytes().into())
            }
            Some(HeapObj::BigInt(n)) => Same::Big(n.clone().into()),
            Some(HeapObj::Bytes(bytes)) => Same::Bytes(bytes.clone()),
            Some(HeapObj::FrozenSet(keys)) => {
                if deep + keys.levels() > DEEPEST_KEY {
                    return Err(self.value_err("the frozenset is too deeply nested for a key"));
                }
                Same::Frozen(keys.clone())
            }
            Some(HeapObj::Instance(obj)) => {
                let has = self.class(obj.class_id).map_or(0, |c| c.has);
                if has & Has::NO_HASH != 0 {
                    return Err(self.no_hash(value));
                }
                if has & Has::HASH != 0 {
                    let own = self.call_special(value, "__hash__", Vec::new(), host)?;
                    match own.map(|v| (self.num(&v), v)) {
                        Some((Some(Num::Int(n)), _)) => Same::Hashed(n),
                        Some((Some(Num::Big(n)), _)) => {
                            let low =
                                n.bitwise(&crate::bigint::BigInt::from_i64(i64::MAX), |a, b| a & b);
                            Same::Hashed(low.to_i64().unwrap_or(0))
                        }
                        // `__hash__ = object.__hash__`
                        None => Same::Object(id),
                        Some(_) => {
                            return Err(self.type_err("__hash__ method should return an integer"));
                        }
                    }
                } else {
                    match &obj.inner {
                        Inner::Value(inner) => {
                            let inner = inner.clone();
                            Same::Value(Box::new(self.key_at(&inner, deep + 1, host)?))
                        }
                        _ => Same::Object(id),
                    }
                }
            }
            _ => Same::Object(id),
        };
        Ok(PyKey::Object(ObjKey { same, id }))
    }

    /// The error of a value that cannot be a key, as a dict or a set says it.
    pub(crate) fn key_for(&mut self, value: &PyVal, what: &str, host: Host) -> Res<PyKey> {
        self.key_of(value, host).map_err(|error| {
            let own = error.exception_kind() == "TypeError"
                && error.message_text().starts_with("unhashable type");
            match own {
                true => {
                    let (of, why) = (self.type_name(value), error.message_text());
                    self.type_err(format!("cannot use '{of}' as a {what} ({why})"))
                }
                false => error,
            }
        })
    }

    pub(crate) fn dict_key(&mut self, value: &PyVal, host: Host) -> Res<PyKey> {
        self.key_for(value, "dict key", host)
    }

    pub(crate) fn set_key(&mut self, value: &PyVal, host: Host) -> Res<PyKey> {
        self.key_for(value, "set element", host)
    }

    /// The same for a value that is looked for: a set finds the `frozenset` with the same members.
    pub(crate) fn key_to_find(&mut self, value: &PyVal, host: Host) -> Res<PyKey> {
        match self.heap.of(value) {
            Some(HeapObj::Set(members)) => {
                let members = members.clone();
                let same = self.new_obj(HeapObj::FrozenSet(Keys::members(members)))?;
                self.set_key(&same, host)
            }
            _ => self.set_key(value, host),
        }
    }

    /// The place of a key among others.
    pub(crate) fn find_key(
        &mut self,
        keys: &[PyKey],
        key: &PyKey,
        mut host: Host,
    ) -> Res<Option<usize>> {
        if key.approx_size() > LONG {
            self.consume_fuel(looks(key, keys.iter()))?;
        }
        if let Some(place) = key.place_in(keys.iter()) {
            return Ok(place);
        }
        for (at, other) in keys.iter().enumerate() {
            let same = match key.same_as(other) {
                Some(same) => same,
                None => self.equal(&other.to_val(), &key.to_val(), host.as_deref_mut())?,
            };
            if same {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// The place of a key in a dict.
    pub(crate) fn place_of(&mut self, dict: ObjId, key: &PyKey, host: Host) -> Res<Option<usize>> {
        let Some(HeapObj::Dict(entries)) = self.heap.get(dict) else {
            return Ok(None);
        };
        let mut fuel = entries.len() as u64 / KEYS_PER_FUEL;
        if key.approx_size() > LONG {
            fuel += looks(key, entries.iter().map(|(k, _)| k));
        }
        let Some(place) = key.place_in(entries.iter().map(|(k, _)| k)) else {
            let bytes: usize = entries.iter().map(|(k, _)| k.approx_size()).sum();
            self.consume_fuel(fuel + bytes as u64 / 512)?;
            let keys = self.keys_of_dict(dict);
            return self.find_key(&keys, key, host);
        };
        self.consume_fuel(fuel)?;
        Ok(place)
    }

    fn keys_of_dict(&self, dict: ObjId) -> Vec<PyKey> {
        match self.heap.get(dict) {
            Some(HeapObj::Dict(entries)) => entries.iter().map(|(k, _)| k.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The place of a key in a set or frozenset.
    fn place_among(&mut self, set: ObjId, key: &PyKey, host: Host) -> Res<Option<usize>> {
        let Some(keys) = self.heap.get(set).and_then(HeapObj::members) else {
            return Ok(None);
        };
        let mut fuel = keys.len() as u64 / KEYS_PER_FUEL;
        if key.approx_size() > LONG {
            fuel += looks(key, keys.iter());
        }
        let Some(place) = key.place_in(keys.iter()) else {
            let bytes: usize = keys.iter().map(PyKey::approx_size).sum();
            self.consume_fuel(fuel + bytes as u64 / 512)?;
            let keys = self.heap.get(set).and_then(HeapObj::members);
            let keys = keys.map_or(Vec::new(), <[PyKey]>::to_vec);
            return self.find_key(&keys, key, host);
        };
        self.consume_fuel(fuel)?;
        Ok(place)
    }

    pub(crate) fn put_key(
        &mut self,
        dict: &PyVal,
        key: PyKey,
        value: PyVal,
        host: Host,
    ) -> Res<()> {
        let PyVal::Handle(id) = dict else {
            return Ok(());
        };
        let place = self.place_of(*id, &key, host)?;
        let added = value.approx_size()
            + if place.is_none() {
                key.approx_size()
            } else {
                0
            };
        self.grow(added)?;
        let mut old = 0;
        if let Some(HeapObj::Dict(entries)) = self.heap.get_mut(*id) {
            match place {
                Some(at) => old = std::mem::replace(&mut entries[at].1, value).approx_size(),
                None => {
                    let len = entries.len();
                    if len < MAX_SEQ_LEN {
                        entries.push((key, value));
                    } else {
                        return Err(self.too_large_row(len + 1));
                    }
                }
            }
        }
        self.heap.shrink(old);
        Ok(())
    }

    /// Puts a key into a set. `false`: it was there.
    pub(crate) fn add_key(&mut self, set: ObjId, key: PyKey, host: Host) -> Res<bool> {
        if self.place_among(set, &key, host)?.is_some() {
            return Ok(false);
        }
        self.grow(key.approx_size())?;
        if let Some(HeapObj::Set(keys)) = self.heap.get_mut(set) {
            keys.push(key);
            let len = keys.len();
            self.may_have(len)?;
        }
        Ok(true)
    }

    /// The members of a value, each once, as keys.
    pub(crate) fn collect_keys(&mut self, value: &PyVal, mut host: Host) -> Res<Vec<PyKey>> {
        if let Some(keys) = self.keys_of(&self.plain(value.clone()))
            && !self.may_ask(value)
        {
            self.consume_fuel(keys.len() as u64 / 16)?;
            return Ok(keys);
        }
        let items = self.collect_items(value, host.as_deref_mut())?;
        let mut keys: Vec<PyKey> = Vec::with_capacity(items.len());
        for (at, item) in items.iter().enumerate() {
            let key = self.set_key(item, host.as_deref_mut())?;
            self.consume_fuel(at as u64 % 4 / 3 + keys.len() as u64 / KEYS_PER_FUEL)?;
            if self.find_key(&keys, &key, host.as_deref_mut())?.is_none() {
                keys.push(key);
            }
        }
        Ok(keys)
    }

    // `in`

    pub(crate) fn contains(&mut self, all: &PyVal, one: &PyVal, mut host: Host) -> Res<bool> {
        if self.may_ask(all) {
            let args = vec![one.clone()];
            if let Some(answer) =
                self.call_special(all, "__contains__", args, host.as_deref_mut())?
            {
                return self.truth(&answer, host);
            }
            let by_hand = self.special(all, "__iter__").is_some()
                || self.special(all, "__getitem__").is_some()
                    && self.is_same(&self.plain(all.clone()), all);
            if by_hand {
                return self.is_among(all, one, host);
            }
        }
        let inner = self.plain(all.clone());
        match &inner {
            PyVal::Str(text) => {
                let PyVal::Str(part) = self.plain(one.clone()) else {
                    let of = self.type_name(one);
                    let why = format!("'in <string>' requires string as left operand, not {of}");
                    return Err(self.type_err(why));
                };
                self.consume_fuel(text.len() as u64 / 1024)?;
                return Ok(text.contains(&part));
            }
            PyVal::Tuple(items) => return Ok(self.position(items, one, host)?.is_some()),
            _ => {}
        }
        let PyVal::Handle(id) = inner else {
            return Err(self.no_container(all));
        };
        match self.heap.get(id) {
            Some(HeapObj::Dict(_)) => {
                let key = self.dict_key(one, host.as_deref_mut())?;
                Ok(self.place_of(id, &key, host)?.is_some())
            }
            Some(HeapObj::Set(_) | HeapObj::FrozenSet(_)) => {
                let key = self.key_to_find(one, host.as_deref_mut())?;
                Ok(self.place_among(id, &key, host)?.is_some())
            }
            Some(HeapObj::List(items)) => {
                // Numbers and texts are compared where they are.
                if matches!(one, PyVal::Int(_) | PyVal::Str(_) | PyVal::None) {
                    let mut ask = false;
                    let found = items.iter().any(|item| match self.equal_at(item, one, 0) {
                        Some(equal) => equal,
                        None => {
                            ask = true;
                            true
                        }
                    });
                    self.pay_compared()?;
                    if !ask {
                        return Ok(found);
                    }
                }
                let items = self.to_vec(&inner)?;
                self.consume_fuel(items.len() as u64 / 16)?;
                Ok(self.position(&items, one, host)?.is_some())
            }
            Some(HeapObj::Deque { .. }) => {
                let items = self.to_vec(&inner)?;
                Ok(self.position(&items, one, host)?.is_some())
            }
            Some(HeapObj::Range { start, stop, step }) => {
                let (start, stop, step) = (*start, *stop, *step);
                match self.num(one) {
                    Some(Num::Float(x)) if x.fract() == 0.0 => {
                        Ok(in_range(x as i64, start, stop, step))
                    }
                    Some(Num::Int(n)) => Ok(in_range(n, start, stop, step)),
                    _ => Ok(false),
                }
            }
            Some(HeapObj::Bytes(bytes)) => {
                let bytes = bytes.clone();
                self.consume_fuel(bytes.len() as u64 / 256)?;
                if let Some(HeapObj::Bytes(part)) = self.heap.of(one) {
                    return Ok(has_bytes(&bytes, part));
                }
                match self.index_of(one) {
                    Some(n @ 0..=255) => Ok(bytes.contains(&(n as u8))),
                    Some(_) => Err(self.value_err("byte must be in range(0, 256)")),
                    None => {
                        let of = self.type_name(one);
                        Err(self.type_err(format!("a bytes-like object is required, not '{of}'")))
                    }
                }
            }
            Some(HeapObj::View { dict, what }) => match what {
                View::Keys => {
                    let dict = PyVal::Handle(*dict);
                    self.contains(&dict, one, host)
                }
                View::Items => {
                    let (dict, PyVal::Tuple(pair)) = (*dict, one) else {
                        return Ok(false);
                    };
                    let [key, value] = &pair[..] else {
                        return Ok(false);
                    };
                    let key = self.dict_key(key, host.as_deref_mut())?;
                    let Some(at) = self.place_of(dict, &key, host.as_deref_mut())? else {
                        return Ok(false);
                    };
                    let there = match self.heap.get(dict) {
                        Some(HeapObj::Dict(entries)) => entries[at].1.clone(),
                        _ => return Ok(false),
                    };
                    self.equal(&there, value, host)
                }
                View::Values => self.is_among(all, one, host),
            },
            Some(HeapObj::Iter(_) | HeapObj::Generator(_)) => self.is_among(all, one, host),
            Some(HeapObj::Native(NativeObjKind::Storage)) => {
                let Some(key) = one.as_str() else {
                    return Ok(false);
                };
                Ok(host.is_some_and(|h| h.storage_get(key).is_some()))
            }
            _ => Err(self.no_container(all)),
        }
    }

    fn no_container(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!(
            "argument of type '{of}' is not a container or iterable"
        ))
    }

    fn is_among(&mut self, all: &PyVal, one: &PyVal, mut host: Host) -> Res<bool> {
        let it = self.iter(all.clone(), host.as_deref_mut())?;
        while let Some(item) = self.next(&it, host.as_deref_mut())? {
            self.consume_fuel(1)?;
            if self.equal(&item, one, host.as_deref_mut())? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The place of the first value that is equal to `one`.
    pub(crate) fn position(
        &mut self,
        items: &[PyVal],
        one: &PyVal,
        mut host: Host,
    ) -> Res<Option<usize>> {
        for (at, item) in items.iter().enumerate() {
            let same = match self.equal_at(item, one, 1) {
                Some(same) => same,
                None => {
                    self.pay_compared()?;
                    self.equal(item, one, host.as_deref_mut())?
                }
            };
            if same {
                self.pay_compared()?;
                return Ok(Some(at));
            }
        }
        self.pay_compared()?;
        Ok(None)
    }

    // Items

    fn index_in(&mut self, idx: &PyVal, of: &str, host: Host) -> Res<i64> {
        if let Some(at) = self.index_of(idx) {
            return Ok(at);
        }
        if let Some(value) = self.asked_index(idx, host)? {
            return self.whole_arg(&value);
        }
        let given = self.type_name(idx);
        Err(self.type_err(match of {
            "string" => format!("string indices must be integers, not '{given}'"),
            "byte" => format!("byte indices must be integers or slices, not {given}"),
            _ => format!("{of} indices must be integers or slices, not {given}"),
        }))
    }

    fn out_of(&self, what: &str) -> PyError {
        self.runtime_err("IndexError", format!("{what} out of range"))
    }

    pub(crate) fn get_item(&mut self, obj: &PyVal, idx: &PyVal, mut host: Host) -> Res {
        match obj {
            PyVal::Str(text) => {
                if let Some(part) = self.slice_parts(idx) {
                    return self.get_slice(obj, &part, host);
                }
                let at = self.index_in(idx, "string", host)?;
                return self.letter(text, at);
            }
            PyVal::Tuple(items) => {
                if let Some(part) = self.slice_parts(idx) {
                    return self.get_slice(obj, &part, host);
                }
                let at = self.index_in(idx, "tuple", host)?;
                let at = place_in(at, items.len()).ok_or_else(|| self.out_of("tuple index"))?;
                return self.copied(items[at].clone());
            }
            _ => {}
        }
        let PyVal::Handle(id) = obj else {
            return Err(self.no_items(obj));
        };
        match self.heap.get(*id) {
            Some(HeapObj::List(items)) => {
                if let PyVal::Int(at) = idx {
                    let at = place_in(*at, items.len()).ok_or_else(|| self.out_of("list index"))?;
                    let value = items[at].clone();
                    return self.copied(value);
                }
                if let Some(part) = self.slice_parts(idx) {
                    return self.get_slice(obj, &part, host);
                }
                let at = self.index_in(idx, "list", host)?;
                self.get_item(obj, &PyVal::Int(at), None)
            }
            Some(HeapObj::Dict(_)) => {
                let key = self.dict_key(idx, host.as_deref_mut())?;
                match self.place_of(*id, &key, host)? {
                    Some(at) => match self.heap.get(*id) {
                        Some(HeapObj::Dict(entries)) => {
                            let value = entries[at].1.clone();
                            self.copied(value)
                        }
                        _ => Ok(PyVal::None),
                    },
                    None => Err(self.err_with("KeyError", vec![idx.clone()])),
                }
            }
            Some(HeapObj::Instance(obj_)) => {
                let inner = match &obj_.inner {
                    Inner::Value(inner) => Some(inner.clone()),
                    _ => None,
                };
                let args = vec![idx.clone()];
                if let Some(value) =
                    self.call_special(obj, "__getitem__", args, host.as_deref_mut())?
                {
                    return Ok(value);
                }
                let Some(inner) = inner else {
                    return Err(self.no_items(obj));
                };
                self.item_or_missing(obj, &inner, idx, host)
            }
            Some(HeapObj::Range { start, stop, step }) => {
                let (start, step) = (i128::from(*start), i128::from(*step));
                let len = i128::from(range_len(start as i64, *stop, step as i64));
                if let Some(part) = self.slice_parts(idx) {
                    return self.get_slice(obj, &part, host);
                }
                let at = i128::from(self.index_in(idx, "range", host)?);
                let at = if at < 0 { at + len } else { at };
                if !(0..len).contains(&at) {
                    return Err(self.out_of("range object index"));
                }
                Ok(PyVal::Int((start + at * step) as i64))
            }
            Some(HeapObj::Deque { items, .. }) => {
                let Some(at) = self.index_of(idx) else {
                    let of = self.type_name(idx);
                    let why = format!("sequence index must be integer, not '{of}'");
                    return Err(self.type_err(why));
                };
                let at = place_in(at, items.len()).ok_or_else(|| self.out_of("deque index"))?;
                let value = items[at].clone();
                self.copied(value)
            }
            Some(HeapObj::Bytes(bytes)) => {
                let bytes = bytes.clone();
                if let Some(part) = self.slice_parts(idx) {
                    return self.get_slice(obj, &part, host);
                }
                let at = self.index_in(idx, "byte", host)?;
                let at = place_in(at, bytes.len()).ok_or_else(|| self.out_of("index"))?;
                Ok(PyVal::Int(bytes[at].into()))
            }
            Some(HeapObj::Iter(_)) => {
                let items = self.settled(obj, host.as_deref_mut())?;
                let list = self.new_list(items)?;
                self.get_item(&list, idx, host)
            }
            Some(HeapObj::Class(_)) => self.class_item(*id, idx, host),
            Some(HeapObj::Alias(alias)) => {
                let origin = alias.origin.clone();
                self.new_alias(&origin, idx)
            }
            Some(HeapObj::Native(NativeObjKind::Match(found))) => {
                crate::regexp::item(self, found, idx)
            }
            Some(HeapObj::Native(NativeObjKind::Storage)) => {
                let Some(key) = idx.as_str() else {
                    return Err(self.type_err("storage keys must be str"));
                };
                let Some(h) = host else {
                    let why = "storage unavailable outside call";
                    return Err(self.runtime_err("RuntimeError", why));
                };
                h.storage_get(key).map(PyVal::Str).ok_or_else(|| {
                    self.runtime_err("KeyError", format!("storage key '{key}' not found"))
                })
            }
            Some(HeapObj::Native(NativeObjKind::Made { class, key })) => {
                let made = (*class, key.clone());
                let idx = self.lowered(idx.clone(), host)?;
                crate::live::get_item(self, made, &idx)
            }
            _ => Err(self.no_items(obj)),
        }
    }

    /// The item of a class derived from `dict`, which may have a `__missing__`.
    pub(crate) fn item_or_missing(
        &mut self,
        obj: &PyVal,
        inner: &PyVal,
        idx: &PyVal,
        mut host: Host,
    ) -> Res {
        if self.kind_of(inner) == Kind::Dict && self.special(obj, "__missing__").is_some() {
            let PyVal::Handle(dict) = inner else {
                return Err(self.no_items(obj));
            };
            let key = self.dict_key(idx, host.as_deref_mut())?;
            if self.place_of(*dict, &key, host.as_deref_mut())?.is_none() {
                let value = self.call_special(obj, "__missing__", vec![idx.clone()], host)?;
                return Ok(value.unwrap_or(PyVal::None));
            }
        }
        self.get_item(inner, idx, host)
    }

    fn no_items(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!("'{of}' object is not subscriptable"))
    }

    fn letter(&mut self, text: &str, at: i64) -> Res {
        let ascii = text.is_ascii();
        let len = if ascii {
            text.len()
        } else {
            text.chars().count()
        };
        let fuel = match ascii {
            true => text.len() / (LETTERS_PER_FUEL * LETTERS_PER_FUEL),
            false => text.len() / LETTERS_PER_FUEL,
        };
        self.consume_fuel(fuel as u64)?;
        let at = place_in(at, len).ok_or_else(|| self.out_of("string index"))?;
        Ok(PyVal::Str(key_of_letter(text, at).unwrap_or_default()))
    }

    /// `list[int]`, `Colour["RED"]`.
    fn class_item(&mut self, id: ObjId, idx: &PyVal, mut host: Host) -> Res {
        let class = PyVal::Handle(id);
        let args = vec![idx.clone()];
        if let Some(value) = self.call_special(&class, "__getitem__", args, host.as_deref_mut())? {
            return Ok(value);
        }
        if let Some(get) = self.class_attr(id, "__class_getitem__") {
            let get = match self.heap.of(&get) {
                Some(HeapObj::ClassMethod(func)) => func.clone(),
                _ => get,
            };
            return self.call(&get, Args::of(vec![class, idx.clone()]), host);
        }
        let native = self.class(id).is_some_and(|c| {
            c.native
                && matches!(
                    c.base,
                    Kind::List
                        | Kind::Dict
                        | Kind::Set
                        | Kind::FrozenSet
                        | Kind::Tuple
                        | Kind::Type
                        | Kind::Deque
                )
        });
        if native {
            return self.new_alias(&class, idx);
        }
        let of = self.class_name(id);
        Err(self.type_err(format!("type '{of}' is not subscriptable")))
    }

    pub(crate) fn new_alias(&mut self, origin: &PyVal, idx: &PyVal) -> Res {
        let args = match idx {
            PyVal::Tuple(items) => items.to_vec(),
            other => vec![other.clone()],
        };
        let texts: Vec<String> = args.iter().map(|a| self.type_text(a)).collect();
        let text = format!("{}[{}]", self.type_text(origin), texts.join(", "));
        self.new_obj(HeapObj::Alias(Box::new(crate::value::PyAlias {
            text,
            origin: origin.clone(),
            args,
            union: false,
        })))
    }

    pub(crate) fn set_item(
        &mut self,
        obj: &PyVal,
        idx: PyVal,
        value: PyVal,
        mut host: Host,
    ) -> Res<()> {
        let refuse = |vm: &Self| {
            let of = vm.type_name(obj);
            vm.type_err(format!("'{of}' object does not support item assignment"))
        };
        let PyVal::Handle(id) = obj else {
            return Err(refuse(self));
        };
        match self.heap.get(*id) {
            Some(HeapObj::List(_)) => {
                if let Some(part) = self.slice_parts(&idx) {
                    return self.set_slice(*id, &part, Some(&value), host);
                }
                let at = self.index_in(&idx, "list", host)?;
                let why = "list assignment index";
                let len = self.len_of(obj, None)?;
                let at = place_in(at, len).ok_or_else(|| self.out_of(why))?;
                self.grow(value.approx_size())?;
                if let Some(HeapObj::List(items)) = self.heap.get_mut(*id) {
                    let old = std::mem::replace(&mut items[at], value);
                    self.heap.shrink(old.approx_size());
                }
                Ok(())
            }
            Some(HeapObj::Dict(_)) => {
                let key = self.dict_key(&idx, host.as_deref_mut())?;
                self.put_key(obj, key, value, host)
            }
            Some(HeapObj::Instance(own)) => {
                let inner = match &own.inner {
                    Inner::Value(inner) => Some(inner.clone()),
                    _ => None,
                };
                if self.special(obj, "__setitem__").is_some() {
                    self.call_special(obj, "__setitem__", vec![idx, value], host)?;
                    return Ok(());
                }
                match inner {
                    Some(inner) => self.set_item(&inner, idx, value, host),
                    None => Err(refuse(self)),
                }
            }
            Some(HeapObj::Deque { items, .. }) => {
                let len = items.len();
                let at = self.index_in(&idx, "deque", host)?;
                let at = place_in(at, len).ok_or_else(|| self.out_of("deque index"))?;
                self.grow(value.approx_size())?;
                if let Some(HeapObj::Deque { items, .. }) = self.heap.get_mut(*id) {
                    items[at] = value;
                }
                Ok(())
            }
            Some(HeapObj::Native(NativeObjKind::Storage)) => {
                let Some(key) = idx.as_str().map(str::to_string) else {
                    return Err(self.type_err("storage keys must be str"));
                };
                let text = self.text_of(&value, false, host.as_deref_mut())?;
                let Some(h) = host else {
                    let why = "storage unavailable outside call";
                    return Err(self.runtime_err("RuntimeError", why));
                };
                if !h.has_perm(cs_mod_api::Permission::Storage) {
                    return Err(self.runtime_err("PermissionError", "storage permission required"));
                }
                h.storage_set(key, text);
                Ok(())
            }
            _ => Err(refuse(self)),
        }
    }

    pub(crate) fn del_item(&mut self, obj: &PyVal, idx: &PyVal, mut host: Host) -> Res<()> {
        let refuse = |vm: &Self| {
            let of = vm.type_name(obj);
            vm.type_err(format!("'{of}' object doesn't support item deletion"))
        };
        let PyVal::Handle(id) = obj else {
            return Err(refuse(self));
        };
        match self.heap.get(*id) {
            Some(HeapObj::List(_) | HeapObj::Deque { .. }) => {
                if let Some(part) = self.slice_parts(idx) {
                    return self.set_slice(*id, &part, None, host);
                }
                let at = self.index_in(idx, "list", host)?;
                let len = self.len_of(obj, None)?;
                let at = place_in(at, len).ok_or_else(|| self.out_of("list assignment index"))?;
                let old = match self.heap.get_mut(*id) {
                    Some(HeapObj::List(items)) => Some(items.remove(at)),
                    Some(HeapObj::Deque { items, changes, .. }) => {
                        *changes = changes.wrapping_add(1);
                        items.remove(at)
                    }
                    _ => None,
                };
                self.consume_fuel((len - at) as u64 / 1024)?;
                self.heap.shrink(old.map_or(0, |v| v.approx_size()));
                Ok(())
            }
            Some(HeapObj::Dict(_)) => {
                let key = self.dict_key(idx, host.as_deref_mut())?;
                match self.take_key(*id, &key, host)? {
                    Some(_) => Ok(()),
                    None => Err(self.err_with("KeyError", vec![idx.clone()])),
                }
            }
            Some(HeapObj::Instance(own)) => {
                let inner = match &own.inner {
                    Inner::Value(inner) => Some(inner.clone()),
                    _ => None,
                };
                let args = vec![idx.clone()];
                if self
                    .call_special(obj, "__delitem__", args, host.as_deref_mut())?
                    .is_some()
                {
                    return Ok(());
                }
                match inner {
                    Some(inner) => self.del_item(&inner, idx, host),
                    None => Err(refuse(self)),
                }
            }
            Some(HeapObj::Native(NativeObjKind::Storage)) => {
                let Some(key) = idx.as_str() else {
                    return Err(self.type_err("storage keys must be str"));
                };
                let Some(h) = host else {
                    let why = "storage unavailable outside call";
                    return Err(self.runtime_err("RuntimeError", why));
                };
                if !h.has_perm(cs_mod_api::Permission::Storage) {
                    return Err(self.runtime_err("PermissionError", "storage permission required"));
                }
                match h.storage_delete(key.to_string()) {
                    true => Ok(()),
                    false => {
                        let why = format!("no '{key}' in the storage");
                        Err(self.runtime_err("KeyError", why))
                    }
                }
            }
            _ => Err(refuse(self)),
        }
    }

    /// Takes a key and its value out of a dict.
    pub(crate) fn take_key(&mut self, dict: ObjId, key: &PyKey, host: Host) -> Res<Option<PyVal>> {
        let Some(at) = self.place_of(dict, key, host)? else {
            return Ok(None);
        };
        let Some(HeapObj::Dict(entries)) = self.heap.get_mut(dict) else {
            return Ok(None);
        };
        let moved = (entries.len() - at) as u64;
        let (key, value) = entries.remove(at);
        self.heap.shrink(key.approx_size() + value.approx_size());
        self.consume_fuel(moved / 1024)?;
        Ok(Some(value))
    }

    // Slices

    fn slice_parts(&self, idx: &PyVal) -> Option<[PyVal; 3]> {
        match self.heap.of(idx) {
            Some(HeapObj::Slice(parts)) => Some((**parts).clone()),
            _ => None,
        }
    }

    /// The places that a slice means in a sequence of this length.
    pub(crate) fn part_of(&mut self, parts: &[PyVal; 3], len: usize, mut host: Host) -> Res<Part> {
        let mut number = |vm: &mut Self, v: &PyVal| -> Res<Option<i64>> {
            if v.is_none() {
                return Ok(None);
            }
            if let Some(n) = vm.index_of(v) {
                return Ok(Some(n));
            }
            match vm.asked_index(v, host.as_deref_mut())? {
                Some(n) => vm.whole_arg(&n).map(Some),
                None => {
                    let why = "slice indices must be integers or None or have an __index__ method";
                    Err(vm.type_err(why))
                }
            }
        };
        let step = number(self, &parts[2])?.unwrap_or(1);
        let (from, to) = (number(self, &parts[0])?, number(self, &parts[1])?);
        if step == 0 {
            return Err(self.value_err("slice step cannot be zero"));
        }
        let step = step.max(-i64::MAX);
        let len = len as i64;
        let (low, high) = if step < 0 { (-1, len - 1) } else { (0, len) };
        let clamp = |n: i64| match n < 0 {
            true => n.saturating_add(len).max(low),
            false => n.min(high),
        };
        let from = from.map_or(if step < 0 { high } else { low }, clamp);
        let to = to.map_or(if step < 0 { low } else { high }, clamp);
        let count = match step < 0 {
            true if to < from => (from - to - 1) / -step + 1,
            false if from < to => (to - from - 1) / step + 1,
            _ => 0,
        };
        Ok(Part {
            from,
            to,
            step,
            count: count as usize,
        })
    }

    fn get_slice(&mut self, obj: &PyVal, parts: &[PyVal; 3], host: Host) -> Res {
        match obj {
            PyVal::Str(text) => {
                let ascii = text.is_ascii();
                let len = if ascii {
                    text.len()
                } else {
                    text.chars().count()
                };
                let part = self.part_of(parts, len, host)?;
                self.consume_fuel(match ascii {
                    true => part.count as u64 / 4096,
                    false => text.len() as u64 / LETTERS_PER_FUEL as u64,
                })?;
                if ascii && part.step == 1 {
                    let from = part.from as usize;
                    let piece = text.get(from..from + part.count).unwrap_or("");
                    return self.new_text(piece.to_string());
                }
                let out: String = match (ascii, part.step) {
                    (true, _) => {
                        self.consume_fuel(part.count as u64 / LETTERS_PER_FUEL as u64)?;
                        part.places()
                            .map(|at| char::from(text.as_bytes()[at]))
                            .collect()
                    }
                    (_, 1) => text
                        .chars()
                        .skip(part.from as usize)
                        .take(part.count)
                        .collect(),
                    _ => {
                        let letters: Vec<char> = text.chars().collect();
                        part.places().map(|at| letters[at]).collect()
                    }
                };
                return self.new_text(out);
            }
            PyVal::Tuple(items) => {
                let part = self.part_of(parts, items.len(), host)?;
                self.consume_fuel(part.count as u64 / 16)?;
                let items = part.places().map(|at| items[at].clone()).collect();
                return self.new_tuple(items);
            }
            _ => {}
        }
        let len = match self.heap.of(obj) {
            Some(HeapObj::List(_) | HeapObj::Bytes(_) | HeapObj::Range { .. }) => {
                self.len_of(obj, None)?
            }
            _ => {
                let made = self.new_obj(HeapObj::Slice(Box::new(parts.clone())))?;
                return self.get_item(obj, &made, host);
            }
        };
        let part = self.part_of(parts, len, host)?;
        self.consume_fuel(part.count as u64 / 16)?;
        let made = match self.heap.of(obj) {
            Some(HeapObj::List(items)) => {
                HeapObj::List(part.places().map(|at| items[at].clone()).collect())
            }
            Some(HeapObj::Bytes(bytes)) => {
                HeapObj::Bytes(part.places().map(|at| bytes[at]).collect())
            }
            Some(HeapObj::Range { start, step, .. }) => {
                let place = |n: i64| i128::from(*start) + i128::from(n) * i128::from(*step);
                // `part_of` takes the largest step for one that is larger.
                let by = self.index_of(&parts[2]).unwrap_or(part.step);
                let all = [
                    place(part.from),
                    place(part.to),
                    i128::from(*step) * i128::from(by),
                ];
                let [Ok(start), Ok(stop), Ok(step)] = all.map(i64::try_from) else {
                    return Err(self.too_long_range());
                };
                HeapObj::Range { start, stop, step }
            }
            _ => return Ok(PyVal::None),
        };
        self.new_obj(made)
    }

    /// What is called, for a text of an error.
    fn call_name(&self, callee: &PyVal) -> String {
        match self.heap.of(callee) {
            Some(HeapObj::Function(f)) => {
                format!("{}.{}()", self.module_of(f.space), &**f.code.qualname)
            }
            Some(HeapObj::BoundMethod { func, .. }) => self.call_name(func),
            Some(HeapObj::Class(class)) => self.full_name(class),
            Some(HeapObj::Builtin(native)) => format!("{}()", self.native_name(native)),
            _ => format!("{}()", self.type_name(callee)),
        }
    }

    /// `list[a:b:c] = values`, or `del` without values.
    fn set_slice(
        &mut self,
        id: ObjId,
        parts: &[PyVal; 3],
        new: Option<&PyVal>,
        mut host: Host,
    ) -> Res<()> {
        let new = match new {
            Some(new) => {
                let collected = self.collect_items(new, host.as_deref_mut());
                collected
                    .map(Some)
                    .map_err(|error| match error.exception_kind() {
                        "TypeError" => self.type_err("must assign iterable to extended slice"),
                        _ => error,
                    })?
            }
            None => None,
        };
        let Some(HeapObj::List(items)) = self.heap.get(id) else {
            return Err(self.type_err("this has no slices"));
        };
        let mut items = items.clone();
        self.consume_fuel(items.len() as u64 / 16)?;
        let part = self.part_of(parts, items.len(), host)?;
        match new {
            Some(new) if part.step == 1 => {
                let from = part.from as usize;
                items.splice(from..from + part.count, new);
                self.may_have(items.len())?;
            }
            Some(new) => {
                if new.len() != part.count {
                    let why = format!(
                        "attempt to assign sequence of size {} to extended slice of size {}",
                        new.len(),
                        part.count
                    );
                    return Err(self.value_err(why));
                }
                for (at, value) in part.places().zip(new) {
                    items[at] = value;
                }
            }
            None => {
                let mut keep = vec![true; items.len()];
                part.places().for_each(|at| keep[at] = false);
                let mut keep = keep.iter();
                items.retain(|_| *keep.next().unwrap_or(&true));
            }
        }
        self.put_items(id, items)
    }

    pub(crate) fn slice_step(&mut self, op: crate::code::Op, host: Host) -> Res<()> {
        use crate::code::Op;
        let step = self.pop();
        let (to, from) = (self.pop(), self.pop());
        let parts = [from, to, step];
        if op == Op::BuildSlice {
            let made = self.new_obj(HeapObj::Slice(Box::new(parts)))?;
            self.push(made);
            return Ok(());
        }
        let object = self.pop();
        if op == Op::GetSlice {
            let value = self.get_slice(&object, &parts, host)?;
            self.push(value);
            return Ok(());
        }
        let value = if op == Op::SetSlice {
            Some(self.pop())
        } else {
            None
        };
        if let PyVal::Handle(id) = object
            && let Some(HeapObj::List(_)) = self.heap.get(id)
        {
            return self.set_slice(id, &parts, value.as_ref(), host);
        }
        let idx = self.new_obj(HeapObj::Slice(Box::new(parts)))?;
        match value {
            Some(value) => self.set_item(&object, idx, value, host),
            None => self.del_item(&object, &idx, host),
        }
    }

    // Building

    pub(crate) fn build_step(&mut self, op: crate::code::Op, mut host: Host) -> Res<()> {
        use crate::code::Op;
        let below = |vm: &Self, n: u32| vm.stack.len().checked_sub(1 + n as usize);
        let target = |vm: &Self, n: u32| match below(vm, n).map(|at| &vm.stack[at]) {
            Some(PyVal::Handle(id)) => *id,
            _ => ObjId(usize::MAX),
        };
        match op {
            Op::BuildSet(count) => {
                let items = self.pop_many(count as usize);
                let mut keys: Vec<PyKey> = Vec::with_capacity(items.len());
                for item in &items {
                    let key = self.set_key(item, host.as_deref_mut())?;
                    self.consume_fuel(keys.len() as u64 / KEYS_PER_FUEL)?;
                    if self.find_key(&keys, &key, host.as_deref_mut())?.is_none() {
                        keys.push(key);
                    }
                }
                let set = self.new_obj(HeapObj::Set(keys))?;
                self.push(set);
            }
            Op::BuildDict(count) => {
                let items = self.pop_many(count as usize * 2);
                let dict = self.new_dict(Vec::with_capacity(count as usize))?;
                let mut items = items.into_iter();
                while let (Some(key), Some(value)) = (items.next(), items.next()) {
                    let key = self.dict_key(&key, host.as_deref_mut())?;
                    self.put_key(&dict, key, value, host.as_deref_mut())?;
                }
                self.push(dict);
            }
            Op::ListAppend(n) => {
                let value = self.pop();
                let id = target(self, n);
                self.append(id, value)?;
            }
            Op::SetAdd(n) => {
                let value = self.pop();
                let id = target(self, n);
                let key = self.set_key(&value, host.as_deref_mut())?;
                self.add_key(id, key, host)?;
            }
            Op::DictAdd(n) => {
                let value = self.pop();
                let key = self.pop();
                let id = target(self, n);
                let key = self.dict_key(&key, host.as_deref_mut())?;
                self.put_key(&PyVal::Handle(id), key, value, host)?;
            }
            Op::ListExtend | Op::ArgsExtend => {
                let more = self.pop();
                let id = target(self, 0);
                if let Err(error) = self.extend(id, &more, host.as_deref_mut()) {
                    let iterable = error.exception_kind() != "TypeError"
                        || self.iter(more.clone(), host).is_ok();
                    if iterable {
                        return Err(error);
                    }
                    let of = self.type_name(&more);
                    let mut why = format!("Value after * must be an iterable, not {of}");
                    if op == Op::ArgsExtend {
                        let callee = self.stack.len().checked_sub(3).map(|at| &self.stack[at]);
                        let name = self.call_name(callee.unwrap_or(&PyVal::None));
                        why = format!("{name} argument after * must be an iterable, not {of}");
                    }
                    return Err(self.type_err(why));
                }
            }
            Op::SetExtend => {
                let more = self.pop();
                let id = target(self, 0);
                for key in self.collect_keys(&more, host.as_deref_mut())? {
                    self.add_key(id, key, host.as_deref_mut())?;
                }
            }
            Op::DictExtend => {
                let more = self.pop();
                let dict = PyVal::Handle(target(self, 0));
                if !self.is_mapping(&more, host.as_deref_mut())? {
                    let of = self.type_name(&more);
                    return Err(self.type_err(format!("'{of}' object is not a mapping")));
                }
                self.merge(&dict, &more, host)?;
            }
            _ => {
                let more = self.pop();
                // Behind it are the object of a method, the list and the dict.
                let callee = self
                    .stack
                    .len()
                    .checked_sub(4)
                    .map(|at| self.stack[at].clone());
                let callee = callee.unwrap_or(PyVal::None);
                if !self.is_mapping(&more, host.as_deref_mut())? {
                    let of = self.type_name(&more);
                    let why = format!(
                        "{} argument after ** must be a mapping, not {of}",
                        self.call_name(&callee)
                    );
                    return Err(self.type_err(why));
                }
                let new = self.new_dict(Vec::new())?;
                self.merge(&new, &more, host)?;
                let dict = PyVal::Handle(target(self, 0));
                let entries = match self.heap.of(&new) {
                    Some(HeapObj::Dict(entries)) => entries.clone(),
                    _ => Vec::new(),
                };
                for (key, value) in entries {
                    let PyKey::Str(text) = &key else {
                        return Err(self.type_err("keywords must be strings"));
                    };
                    let PyVal::Handle(id) = dict else { continue };
                    if self.place_of(id, &key, None)?.is_some() {
                        let of = self.call_name(&callee);
                        let why = format!("{of} got multiple values for keyword argument '{text}'");
                        return Err(self.type_err(why));
                    }
                    self.put_key(&dict, key, value, None)?;
                }
            }
        }
        Ok(())
    }

    fn is_mapping(&mut self, value: &PyVal, host: Host) -> Res<bool> {
        if self.kind_of(value) == Kind::Dict {
            return Ok(true);
        }
        let object = matches!(self.heap.of(value), Some(HeapObj::Instance(_)));
        Ok(object && self.try_attr(value, "keys", host)?.is_some())
    }

    pub(crate) fn append(&mut self, id: ObjId, value: PyVal) -> Res<()> {
        let size = value.approx_size();
        self.grow(size)?;
        if let Some(HeapObj::List(items)) = self.heap.get_mut(id) {
            if items.len() >= MAX_SEQ_LEN {
                let count = items.len() + 1;
                return Err(self.too_large_row(count));
            }
            items.push(value);
        }
        Ok(())
    }

    // Unpacking and `match`

    pub(crate) fn unpack(&mut self, count: usize, mut host: Host) -> Res<()> {
        let value = self.pop();
        let known = matches!(self.kind_of(&value), Kind::List | Kind::Tuple | Kind::Dict)
            && !matches!(self.heap.of(&value), Some(HeapObj::Instance(_)));
        let items = if known {
            self.to_vec(&value)?
        } else {
            // One more than is needed, and no more: it may have no end.
            let it = self
                .iter(value.clone(), host.as_deref_mut())
                .map_err(|error| match error.exception_kind() {
                    "TypeError" if error.message_text().ends_with("object is not iterable") => {
                        let of = self.type_name(&value);
                        self.type_err(format!("cannot unpack non-iterable {of} object"))
                    }
                    _ => error,
                })?;
            let mut items = Vec::new();
            while items.len() <= count
                && let Some(item) = self.next(&it, host.as_deref_mut())?
            {
                items.push(item);
            }
            items
        };
        let len = items.len();
        if len < count {
            let why = format!("not enough values to unpack (expected {count}, got {len})");
            return Err(self.value_err(why));
        }
        if len > count {
            let why = match known {
                true => format!("too many values to unpack (expected {count}, got {len})"),
                false => format!("too many values to unpack (expected {count})"),
            };
            return Err(self.value_err(why));
        }
        self.stack.extend(items.into_iter().rev());
        Ok(())
    }

    /// `a, *b, c = value`.
    pub(crate) fn unpack_star(&mut self, before: usize, after: usize, host: Host) -> Res<()> {
        let value = self.pop();
        let mut items =
            self.collect_items(&value, host)
                .map_err(|error| match error.exception_kind() {
                    "TypeError" if error.message_text().ends_with("object is not iterable") => {
                        let of = self.type_name(&value);
                        self.type_err(format!("cannot unpack non-iterable {of} object"))
                    }
                    _ => error,
                })?;
        let (len, least) = (items.len(), before + after);
        if len < least {
            let why = format!("not enough values to unpack (expected at least {least}, got {len})");
            return Err(self.value_err(why));
        }
        let last = items.split_off(len - after);
        let middle = items.split_off(before);
        let middle = self.new_list(middle)?;
        self.stack.extend(last.into_iter().rev());
        self.push(middle);
        self.stack.extend(items.into_iter().rev());
        Ok(())
    }

    pub(crate) fn match_step(
        &mut self,
        op: crate::code::Op,
        code: &crate::code::Code,
        mut host: Host,
    ) -> Res<()> {
        use crate::code::Op;
        match op {
            Op::MatchSeq(count, more) => {
                let value = self.pop();
                let kind = self.kind_of(&value);
                let fine = matches!(kind, Kind::List | Kind::Tuple | Kind::Range | Kind::Deque);
                let len = if fine { self.len_of(&value, host)? } else { 0 };
                let count = count as usize;
                let fine = fine && if more { len >= count } else { len == count };
                self.push(PyVal::Bool(fine));
            }
            Op::MatchMap => {
                let value = self.pop();
                self.push(PyVal::Bool(self.kind_of(&value) == Kind::Dict));
            }
            Op::MatchKeys => {
                let (keys, value) = (self.pop(), self.pop());
                let dict = self.plain(value);
                let PyVal::Handle(id) = dict else {
                    self.push(PyVal::None);
                    return Ok(());
                };
                let mut values = Vec::new();
                for key in self.to_vec(&keys)? {
                    let key = self.dict_key(&key, host.as_deref_mut())?;
                    let Some(at) = self.place_of(id, &key, host.as_deref_mut())? else {
                        self.push(PyVal::None);
                        return Ok(());
                    };
                    if let Some(HeapObj::Dict(entries)) = self.heap.get(id) {
                        values.push(entries[at].1.clone());
                    }
                }
                let values = self.new_tuple(values)?;
                self.push(values);
            }
            Op::MatchRest => {
                let (keys, value) = (self.pop(), self.pop());
                let dict = self.plain(value);
                let entries = match self.heap.of(&dict) {
                    Some(HeapObj::Dict(entries)) => entries.clone(),
                    _ => Vec::new(),
                };
                let rest = self.new_dict(entries)?;
                if let PyVal::Handle(id) = rest {
                    for key in self.to_vec(&keys)? {
                        let key = self.dict_key(&key, host.as_deref_mut())?;
                        self.take_key(id, &key, host.as_deref_mut())?;
                    }
                }
                self.push(rest);
            }
            Op::MatchClass(count, names) => {
                let (class, value) = (self.pop(), self.pop());
                let names = &code.named[names as usize];
                let found = self.match_class(&value, &class, count.into(), names, host)?;
                let found = match found {
                    Some(values) => self.new_tuple(values)?,
                    None => PyVal::None,
                };
                self.push(found);
            }
            _ => {}
        }
        Ok(())
    }

    fn match_class(
        &mut self,
        value: &PyVal,
        class: &PyVal,
        count: usize,
        names: &[crate::value::Name],
        mut host: Host,
    ) -> Res<Option<Vec<PyVal>>> {
        let kind = match self.heap.of(class) {
            Some(HeapObj::Class(class)) => class.base,
            Some(HeapObj::NativeFn(_)) => Kind::Game,
            _ => return Err(self.type_err("called match pattern must be a class")),
        };
        if self.is_instance(value, class, host.as_deref_mut())? != Some(true) {
            return Ok(None);
        }
        let mut out = Vec::new();
        if count > 0 {
            let args = self.try_attr(class, "__match_args__", host.as_deref_mut())?;
            let itself = matches!(
                kind,
                Kind::Bool
                    | Kind::Bytes
                    | Kind::Dict
                    | Kind::Float
                    | Kind::FrozenSet
                    | Kind::Int
                    | Kind::List
                    | Kind::Set
                    | Kind::Str
                    | Kind::Tuple
            );
            let most = match &args {
                Some(args) => self.to_vec(args)?.len(),
                None => usize::from(itself),
            };
            if count > most {
                let of = self.get_attr(class, "__name__", None)?;
                let of = self.val_to_str(&of);
                let s = if most == 1 { "" } else { "s" };
                let why =
                    format!("{of}() accepts {most} positional sub-pattern{s} ({count} given)");
                return Err(self.type_err(why));
            }
            match args {
                Some(args) => {
                    for name in self.to_vec(&args)?.iter().take(count) {
                        let Some(name) = name.as_str() else {
                            return Err(self.type_err("__match_args__ elements must be strings"));
                        };
                        match self.try_attr(value, name, host.as_deref_mut())? {
                            Some(part) => out.push(part),
                            None => return Ok(None),
                        }
                    }
                }
                None => out.push(value.clone()),
            }
        }
        for name in names {
            match self.try_attr(value, name, host.as_deref_mut())? {
                Some(part) => out.push(part),
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }
}

/// The items over and over.
fn many(items: &[PyVal], times: usize) -> Vec<PyVal> {
    // The length of nothing says nothing about how often.
    let times = if items.is_empty() { 0 } else { times };
    let mut all = Vec::with_capacity(items.len() * times);
    for _ in 0..times {
        all.extend_from_slice(items);
    }
    all
}

pub(crate) fn range_len(start: i64, stop: i64, step: i64) -> u64 {
    match step > 0 {
        true if start < stop => (stop.abs_diff(start) - 1) / step.unsigned_abs() + 1,
        false if start > stop => (start.abs_diff(stop) - 1) / step.unsigned_abs() + 1,
        _ => 0,
    }
}

fn in_range(n: i64, start: i64, stop: i64, step: i64) -> bool {
    let inside = if step > 0 {
        start <= n && n < stop
    } else {
        stop < n && n <= start
    };
    inside && (i128::from(n) - i128::from(start)) % i128::from(step) == 0
}

/// Whether two objects of the game are the same thing in the game.
fn same_game(a: &NativeObjKind, b: &NativeObjKind) -> bool {
    use NativeObjKind as N;
    match (a, b) {
        (N::Player(a), N::Player(b)) => a == b,
        (N::Entity(a), N::Entity(b)) => a == b,
        (N::Weapon { slot, id }, N::Weapon { slot: s, id: i }) => slot == s && id == i,
        (N::Cvar { name, .. }, N::Cvar { name: other, .. }) => name == other,
        (N::Mod, N::Mod)
        | (N::Vfx, N::Vfx)
        | (N::Storage, N::Storage)
        | (N::Leaderboard, N::Leaderboard)
        | (N::Round, N::Round) => true,
        (N::Made { class, key }, N::Made { class: c, key: k }) => {
            class == c && format!("{key:?}") == format!("{k:?}")
        }
        _ => false,
    }
}

/// Whether an object has a value of the interpreter in it, as one of a class derived from `int`.
pub(crate) fn has_value(vm: &PyVm, value: &PyVal) -> bool {
    match vm.heap.of(value) {
        Some(HeapObj::Instance(obj)) => matches!(obj.inner, Inner::Value(_)),
        _ => true,
    }
}
