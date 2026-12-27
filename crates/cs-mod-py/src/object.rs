//! Classes, attributes and what an object is as a text.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::ast::BinOp;
use crate::builtins::Args;
use crate::error::PyError;
use crate::format::float_repr;
use crate::run::{LONG, Next};
use crate::shared::Keys;
use crate::value::{
    Attrs, Has, HeapObj, Inner, Kind, Name, NativeObjKind, ObjId, PyAlias, PyClass, PyInstance,
    PyIter, PyKey, PyVal, UNBOUND, View,
};
use crate::vm::{Host, MAX_STR_LEN, PyVm, Res};

/// The flags of [`Has`] that do not fit there.
pub(crate) const GETATTRIBUTE: u16 = 4096;
/// Its metaclass looks for abstract methods.
pub(crate) const ABC: u16 = 8192;

/// How deep a text goes into lists in lists.
const DEEPEST_TEXT: usize = 100;

/// The attributes of classes that were looked for last.
#[derive(Debug, Default)]
pub struct Found(Vec<Option<Entry>>);

#[derive(Debug, Clone)]
struct Entry {
    class: ObjId,
    name: Name,
    value: Option<PyVal>,
}

impl Found {
    const SIZE: usize = 512;

    pub(crate) fn forget(&mut self) {
        self.0.clear();
    }

    fn place(class: ObjId, name: &str) -> usize {
        let name = name.as_ptr() as usize >> 3;
        (name ^ class.0.wrapping_mul(31)) % Self::SIZE
    }
}

/// The name that is most like `name`, as Python looks for it.
pub(crate) fn nearest<'a>(name: &str, known: &[&'a str]) -> Option<&'a str> {
    const MOVE: usize = 2;
    let cost = |a: char, b: char| match a == b {
        true => 0,
        false if a.eq_ignore_ascii_case(&b) => 1,
        false => MOVE,
    };
    let a: Vec<char> = name.chars().collect();
    if a.len() > 40 || known.len() > 750 {
        return None;
    }
    let mut best = None;
    for other in known {
        let b: Vec<char> = other.chars().collect();
        if b.len() > 40 || *other == name {
            continue;
        }
        let most = (a.len() + b.len() + 3) * MOVE / 6;
        let mut row: Vec<usize> = (0..=b.len()).map(|n| n * MOVE).collect();
        for (i, x) in a.iter().enumerate() {
            let mut diagonal = row[0];
            row[0] = (i + 1) * MOVE;
            for (j, y) in b.iter().enumerate() {
                let new = (diagonal + cost(*x, *y)).min(row[j].min(row[j + 1]) + MOVE);
                diagonal = std::mem::replace(&mut row[j + 1], new);
            }
        }
        let far = row[b.len()];
        if far <= most && best.is_none_or(|(least, _)| far < least) {
            best = Some((far, *other));
        }
    }
    best.map(|(_, name)| name)
}

/// The classes of the modules that say their module in errors.
const IN_C: [(&str, &str); 10] = [
    ("collections", "deque"),
    ("datetime", "date"),
    ("datetime", "datetime"),
    ("datetime", "time"),
    ("datetime", "timedelta"),
    ("datetime", "timezone"),
    ("collections", "defaultdict"),
    ("collections", "OrderedDict"),
    ("functools", "partial"),
    ("types", "SimpleNamespace"),
];

/// So many classes can a class be derived from.
const MOST_CLASSES: usize = 100;

impl PyVm {
    /// The types of the interpreter, with the methods they have.
    pub(crate) fn make_types(&mut self) -> Res<()> {
        let builtins = Name::from("builtins");
        let collections = Name::from("collections");
        let first = self.heap.slots();
        let id = |kind: Kind| ObjId(first + kind as usize);
        for (kind, name) in Kind::ALL {
            let base = match kind {
                Kind::Bool => Kind::Int,
                _ => Kind::Object,
            };
            let mut mro = vec![id(kind)];
            let mut bases = Vec::new();
            if kind != Kind::Object {
                bases.push(id(base));
                mro.push(id(base));
                if base != Kind::Object {
                    mro.push(id(Kind::Object));
                }
            }
            let name = Name::from(name);
            let class = PyClass {
                name: name.clone(),
                qualname: name,
                module: if kind == Kind::Deque {
                    collections.clone()
                } else {
                    builtins.clone()
                },
                bases,
                mro,
                meta: id(Kind::Type),
                attrs: Attrs::default(),
                base: kind,
                native: true,
                has: 0,
            };
            let made = self.alloc(HeapObj::Class(Box::new(class)))?;
            debug_assert_eq!(made, id(kind));
            self.types.push(made);
        }
        for (kind, _) in Kind::ALL {
            let mut attrs = Attrs::default();
            for native in crate::builtins::methods(kind) {
                let func = self.native_fn(native)?;
                attrs.put(native.name, func);
            }
            if matches!(kind, Kind::List | Kind::Dict | Kind::Set | Kind::Deque) {
                attrs.put("__hash__", PyVal::None);
            }
            if let Some(HeapObj::Class(class)) = self.heap.get_mut(id(kind)) {
                class.attrs = attrs;
            }
        }
        self.not_implemented = self.new_obj(HeapObj::NotImplemented)?;
        self.ellipsis = self.new_obj(HeapObj::Ellipsis)?;
        Ok(())
    }

    pub(crate) fn class(&self, id: ObjId) -> Option<&PyClass> {
        match self.heap.get(id) {
            Some(HeapObj::Class(class)) => Some(class),
            _ => None,
        }
    }

    pub(crate) fn class_name(&self, id: ObjId) -> String {
        self.class(id)
            .map_or_else(String::new, |c| c.name.to_string())
    }

    /// The type of the interpreter that a value has or is made of.
    pub(crate) fn kind_of(&self, value: &PyVal) -> Kind {
        match value {
            PyVal::None => Kind::None,
            PyVal::Bool(_) => Kind::Bool,
            PyVal::Int(_) => Kind::Int,
            PyVal::Float(_) => Kind::Float,
            PyVal::Str(_) => Kind::Str,
            PyVal::Tuple(_) => Kind::Tuple,
            PyVal::Handle(id) => match self.heap.get(*id) {
                Some(obj) => self.kind_of_obj(obj),
                None => Kind::Object,
            },
        }
    }

    fn kind_of_obj(&self, obj: &HeapObj) -> Kind {
        match obj {
            HeapObj::List(_) => Kind::List,
            HeapObj::Dict(_) => Kind::Dict,
            HeapObj::Set(_) => Kind::Set,
            HeapObj::Function(_) => Kind::Function,
            HeapObj::BoundMethod { .. } => Kind::Method,
            HeapObj::NativeFn(_)
            | HeapObj::BoundNativeMethod { .. }
            | HeapObj::BoundBuiltin { .. } => Kind::Builtin,
            HeapObj::Builtin(native) => match native.method {
                true => Kind::BuiltinMethod,
                false => Kind::Builtin,
            },
            HeapObj::Class(_) => Kind::Type,
            HeapObj::Instance(obj) => self.class(obj.class_id).map_or(Kind::Object, |c| c.base),
            HeapObj::Native(NativeObjKind::Module { .. }) | HeapObj::Lib(_) => Kind::Module,
            HeapObj::Native(_) => Kind::Game,
            HeapObj::BigInt(_) => Kind::Int,
            HeapObj::Bytes(_) => Kind::Bytes,
            HeapObj::FrozenSet(_) => Kind::FrozenSet,
            HeapObj::Range { .. } => Kind::Range,
            HeapObj::Slice(_) => Kind::Slice,
            HeapObj::Iter(it) => match &it.iter {
                PyIter::Zip { .. } => Kind::Zip,
                PyIter::Map { .. } => Kind::Map,
                PyIter::Filter { .. } => Kind::Filter,
                PyIter::Enumerate { .. } => Kind::Enumerate,
                PyIter::Reversed { .. } => Kind::Reversed,
                _ => Kind::Iterator,
            },
            HeapObj::Generator(_) => Kind::Generator,
            HeapObj::View { what, .. } => match what {
                View::Keys => Kind::Keys,
                View::Values => Kind::Values,
                View::Items => Kind::Items,
            },
            HeapObj::Deque { .. } => Kind::Deque,
            HeapObj::Property(_) => Kind::Property,
            HeapObj::StaticMethod(_) => Kind::StaticMethod,
            HeapObj::ClassMethod(_) => Kind::ClassMethod,
            HeapObj::Super { .. } => Kind::Super,
            HeapObj::Alias(alias) => match alias.union {
                true => Kind::Union,
                false => Kind::Alias,
            },
            HeapObj::Cell(_) | HeapObj::Names(_) => Kind::Cell,
            HeapObj::Ellipsis => Kind::Ellipsis,
            HeapObj::NotImplemented => Kind::NotImplemented,
        }
    }

    pub(crate) fn class_of(&self, value: &PyVal) -> ObjId {
        match self.heap.of(value) {
            Some(HeapObj::Instance(obj)) => obj.class_id,
            Some(HeapObj::Class(class)) => class.meta,
            _ => self.kind_id(self.kind_of(value)),
        }
    }

    pub fn type_name(&self, val: &PyVal) -> String {
        if let Some(kind) = self.game(val) {
            return match kind {
                NativeObjKind::Mod => "Mod".to_string(),
                NativeObjKind::Vfx => "Vfx".to_string(),
                NativeObjKind::Storage => "Storage".to_string(),
                NativeObjKind::Leaderboard => "Leaderboard".to_string(),
                NativeObjKind::Player(_) => "Player".to_string(),
                NativeObjKind::Entity(_) => "Entity".to_string(),
                NativeObjKind::Event(_) => "Event".to_string(),
                NativeObjKind::Menu(_) => "Menu".to_string(),
                NativeObjKind::CustomWeapon(_) => "CustomWeapon".to_string(),
                NativeObjKind::Cvar { .. } => "Cvar".to_string(),
                NativeObjKind::Pattern(_) => "re.Pattern".to_string(),
                NativeObjKind::Match(_) => "re.Match".to_string(),
                NativeObjKind::Round => "Round".to_string(),
                NativeObjKind::Weapon { .. } => "Weapon".to_string(),
                NativeObjKind::Module { .. } => "module".to_string(),
                NativeObjKind::Decorator(_) => "decorator".to_string(),
                NativeObjKind::Made { class, .. } => (*class).to_string(),
                NativeObjKind::ExceptionType(_) => "type".to_string(),
                NativeObjKind::ExceptionObj { kind, .. } => kind.clone(),
            };
        }
        if let Some(HeapObj::Iter(it)) = self.heap.of(val) {
            return self.iterator_name(&it.iter).to_string();
        }
        let class = self.class_of(val);
        // Classes that are written in C in CPython have the module in their name.
        match self.class(class) {
            Some(c) if IN_C.contains(&(&*c.module, &*c.qualname)) => self.full_name(c),
            _ => self.class_name(class),
        }
    }

    fn iterator_name(&self, it: &PyIter) -> &'static str {
        match it {
            PyIter::Range { .. } => "range_iterator",
            PyIter::Seq { of, .. } => match self.kind_of(of) {
                Kind::Tuple => "tuple_iterator",
                _ => "list_iterator",
            },
            PyIter::Text { text, .. } if text.is_ascii() => "str_ascii_iterator",
            PyIter::Text { .. } => "str_iterator",
            PyIter::Bytes { .. } => "bytes_iterator",
            PyIter::Dict { what, .. } => match what {
                View::Keys => "dict_keyiterator",
                View::Values => "dict_valueiterator",
                View::Items => "dict_itemiterator",
            },
            PyIter::Set { .. } => "set_iterator",
            PyIter::Deque { .. } => "_collections._deque_iterator",
            PyIter::Reversed { of, .. } => match self.kind_of(of) {
                Kind::List => "list_reverseiterator",
                _ => "reversed",
            },
            PyIter::ReversedDict { what, .. } => match what {
                View::Keys => "dict_reversekeyiterator",
                View::Values => "dict_reversevalueiterator",
                View::Items => "dict_reverseitemiterator",
            },
            PyIter::Enumerate { .. } => "enumerate",
            PyIter::Zip { .. } => "zip",
            PyIter::Map { .. } => "map",
            PyIter::Filter { .. } => "filter",
            PyIter::Call { .. } => "callable_iterator",
            PyIter::Index { .. } | PyIter::Done => "iterator",
        }
    }

    /// `type(value)`.
    pub(crate) fn type_value(&mut self, value: &PyVal) -> Res {
        match self.game(value) {
            None | Some(NativeObjKind::Module { .. }) => {
                return Ok(PyVal::Handle(self.class_of(value)));
            }
            Some(_) => {}
        }
        let name = self.type_name(value);
        if let Some(PyVal::Handle(id)) = self.modules.get("cs16")
            && let Some(HeapObj::Native(NativeObjKind::Module { attrs, .. })) = self.heap.get(*id)
            && let Some(class) = attrs.get(&name)
        {
            return Ok(class.clone());
        }
        if let Some(class) = self.game_types.get(&name) {
            return Ok(class.clone());
        }
        let text = Name::from(name.as_str());
        let object = self.kind_id(Kind::Object);
        let class = PyClass {
            name: text.clone(),
            qualname: text,
            module: "cs16".into(),
            bases: vec![object],
            mro: vec![object],
            meta: self.kind_id(Kind::Type),
            attrs: Attrs::default(),
            base: Kind::Game,
            native: true,
            has: 0,
        };
        let class = self.new_obj(HeapObj::Class(Box::new(class)))?;
        self.game_types.insert(name, class.clone());
        Ok(class)
    }

    pub(crate) fn is_subclass(&self, class: ObjId, of: ObjId) -> bool {
        class == of || self.class(class).is_some_and(|c| c.mro.contains(&of))
    }

    /// `isinstance`; `None` if the class is none.
    pub(crate) fn is_instance(
        &mut self,
        value: &PyVal,
        of: &PyVal,
        mut host: Host,
    ) -> Res<Option<bool>> {
        if let PyVal::Tuple(all) = of {
            self.consume_fuel(all.len() as u64 / 16)?;
            for one in all {
                match self.is_instance(value, one, host.as_deref_mut())? {
                    Some(false) => {}
                    other => return Ok(other),
                }
            }
            return Ok(Some(false));
        }
        Ok(match self.heap.of(of) {
            Some(HeapObj::Class(class)) => {
                let PyVal::Handle(id) = of else {
                    return Ok(None);
                };
                if self.is_subclass(self.class_of(value), *id) {
                    return Ok(Some(true));
                }
                if class.base == Kind::Game && class.native {
                    return Ok(Some(*class.name == *self.type_name(value)));
                }
                let meta = class.meta;
                if meta != self.kind_id(Kind::Type)
                    && let Some(check) = self.type_attr(meta, "__instancecheck__")
                    && matches!(self.heap.of(&check), Some(HeapObj::Function(_)))
                {
                    let args = Args::of(vec![of.clone(), value.clone()]);
                    let answer = self.call(&check, args, host.as_deref_mut())?;
                    return Ok(Some(self.truth(&answer, host)?));
                }
                Some(false)
            }
            // `Player`, `Menu` and the others of the game are functions that make one.
            Some(HeapObj::NativeFn(name)) => {
                let name = name.strip_prefix("cs16.");
                let name = name.map(|n| n.strip_prefix("new.").unwrap_or(n));
                name.map(|class| match self.game(value) {
                    // What the game tells in one piece, as `CallTime`.
                    Some(NativeObjKind::Module { name, .. }) => name == class,
                    Some(_) => class == self.type_name(value),
                    None => false,
                })
            }
            Some(HeapObj::Alias(alias)) if alias.union => {
                let args = PyVal::tuple(alias.args.clone());
                return self.is_instance(value, &args, host);
            }
            Some(HeapObj::Alias(_)) => {
                let why = "isinstance() argument 2 cannot be a parameterized generic";
                return Err(self.type_err(why));
            }
            None if of.is_none() => Some(value.is_none()),
            _ => None,
        })
    }

    // Attributes

    pub(crate) fn class_attr(&self, class: ObjId, name: &str) -> Option<PyVal> {
        let class = self.class(class)?;
        class
            .mro
            .iter()
            .find_map(|id| self.class(*id)?.attrs.get(name).cloned())
    }

    /// The same, but it remembers what it found.
    pub(crate) fn type_attr(&mut self, class: ObjId, name: &str) -> Option<PyVal> {
        let at = Found::place(class, name);
        if let Some(Some(entry)) = self.found.0.get(at)
            && entry.class == class
            && *entry.name == *name
        {
            return entry.value.clone();
        }
        let value = self.class_attr(class, name);
        if self.found.0.is_empty() {
            self.found.0.resize(Found::SIZE, None);
        }
        self.found.0[at] = Some(Entry {
            class,
            name: name.into(),
            value: value.clone(),
        });
        value
    }

    /// A method that is written in Python, by the class of `value`.
    pub(crate) fn special(&mut self, value: &PyVal, name: &str) -> Option<PyVal> {
        let class = match self.heap.of(value)? {
            HeapObj::Instance(obj) => obj.class_id,
            HeapObj::Class(class) if class.meta != self.kind_id(Kind::Type) => class.meta,
            _ => return None,
        };
        let found = self.type_attr(class, name)?;
        match self.heap.of(&found) {
            // `__getattr__ = dict.get` in a class of the plugin counts too.
            Some(HeapObj::Builtin(_)) if !self.own_has(class, name) => None,
            _ => Some(found),
        }
    }

    /// Whether a class of the plugin, and not of the interpreter, gives this name.
    fn own_has(&self, class: ObjId, name: &str) -> bool {
        let mro = self.class(class).map_or(&[][..], |c| &c.mro);
        let mut own = mro
            .iter()
            .filter_map(|id| self.class(*id))
            .take_while(|c| !c.native);
        own.any(|c| c.attrs.get(name).is_some())
    }

    /// Calls such a method, `None` if there is none.
    /// Whether the class of an object has this method, without the methods of the interpreter.
    pub(crate) fn has_special(&self, value: &PyVal, name: &str) -> bool {
        let class = self.class_of(value);
        self.class_attr(class, name).is_some_and(|v| {
            let builtin = matches!(self.heap.of(&v), Some(HeapObj::Builtin(_)));
            !v.is_none() && (!builtin || self.own_has(class, name))
        })
    }

    pub(crate) fn call_special(
        &mut self,
        value: &PyVal,
        name: &str,
        args: Vec<PyVal>,
        host: Host,
    ) -> Res<Option<PyVal>> {
        let Some(func) = self.special(value, name) else {
            return Ok(None);
        };
        if func.is_none() {
            let of = self.type_name(value);
            return Err(self.type_err(format!("'{of}' object does not support {name}")));
        }
        let mut pos = Vec::with_capacity(args.len() + 1);
        let func = match self.heap.of(&func) {
            Some(HeapObj::Function(_)) => {
                pos.push(value.clone());
                func
            }
            _ => self.bound(func, value, self.class_of(value), None)?,
        };
        pos.extend(args);
        self.call(&func, Args::of(pos), host).map(Some)
    }

    /// What an attribute of a class is for an object of it.
    pub(crate) fn bound(
        &mut self,
        found: PyVal,
        receiver: &PyVal,
        class: ObjId,
        host: Host,
    ) -> Res {
        let made = match self.heap.of(&found) {
            Some(HeapObj::Function(_)) => HeapObj::BoundMethod {
                receiver: receiver.clone(),
                func: found,
            },
            Some(HeapObj::Builtin(native)) if native.method => HeapObj::BoundBuiltin {
                receiver: receiver.clone(),
                native,
            },
            Some(HeapObj::StaticMethod(func)) => return Ok(func.clone()),
            Some(HeapObj::ClassMethod(func)) => {
                let func = func.clone();
                return self.for_class(func, class, host);
            }
            Some(HeapObj::Property(parts)) => {
                let getter = parts[0].clone();
                if getter.is_none() {
                    return Err(self.no_property(&found, receiver, class, "getter"));
                }
                if let PyVal::Int(at) = getter
                    && let PyVal::Tuple(items) = self.plain(receiver.clone())
                {
                    return Ok(items.get(at as usize).cloned().unwrap_or(PyVal::None));
                }
                return self.call1(&getter, receiver.clone(), host);
            }
            Some(HeapObj::Instance(_)) if self.has_special(&found, "__get__") => {
                let args = vec![receiver.clone(), PyVal::Handle(class)];
                let value = self.nested(|vm| vm.call_special(&found, "__get__", args, host))?;
                return Ok(value.unwrap_or(PyVal::None));
            }
            _ => return Ok(found),
        };
        self.new_obj(made)
    }

    fn for_class(&mut self, func: PyVal, class: ObjId, host: Host) -> Res {
        if matches!(
            self.heap.of(&func),
            Some(HeapObj::Function(_) | HeapObj::Builtin(_))
        ) {
            return self.new_obj(HeapObj::BoundMethod {
                receiver: PyVal::Handle(class),
                func,
            });
        }
        let meta = self.class_of(&PyVal::Handle(class));
        self.nested(|vm| vm.bound(func, &PyVal::Handle(class), meta, host))
    }

    fn no_property(&self, property: &PyVal, value: &PyVal, class: ObjId, what: &str) -> PyError {
        if let Some(HeapObj::Property(parts)) = self.heap.of(property)
            && matches!(parts[0], PyVal::Int(_))
        {
            let how = if what == "setter" { "set" } else { "delete" };
            return self.runtime_err("AttributeError", format!("can't {how} attribute"));
        }
        let mro = self.class(class).map_or(Vec::new(), |c| c.mro.clone());
        let named = mro.iter().filter_map(|id| self.class(*id)).find_map(|c| {
            let same =
                |v: &PyVal| matches!((v, property), (PyVal::Handle(a), PyVal::Handle(b)) if a == b);
            c.attrs
                .iter()
                .find(|(_, v)| same(v))
                .map(|(n, _)| n.clone())
        });
        let of = self.type_name(value);
        let name = named.unwrap_or_else(|| "?".into());
        let why = format!("property '{name}' of '{of}' object has no {what}");
        self.runtime_err("AttributeError", why)
    }

    pub(crate) fn no_attr(&self, object: &PyVal, name: &str) -> PyError {
        let why = match self.heap.of(object) {
            Some(HeapObj::Class(class)) => {
                format!("type object '{}' has no attribute '{name}'", class.name)
            }
            Some(HeapObj::Lib(at)) => {
                let module = self.libs[*at as usize].name;
                format!("module '{module}' has no attribute '{name}'")
            }
            Some(HeapObj::Native(NativeObjKind::Module { name: module, .. })) => {
                format!("module '{module}' has no attribute '{name}'")
            }
            _ => format!(
                "'{}' object has no attribute '{name}'",
                self.type_name(object)
            ),
        };
        self.runtime_err("AttributeError", why)
    }

    pub(crate) fn get_attr(&mut self, object: &PyVal, name: &str, host: Host) -> Res {
        match self.attr(object, name, host)? {
            Some(value) => self.copied(value),
            None => Err(self.no_attr(object, name)),
        }
    }

    /// `None` instead of an `AttributeError`, for `hasattr` and `getattr` with a default.
    pub(crate) fn try_attr(
        &mut self,
        object: &PyVal,
        name: &str,
        host: Host,
    ) -> Res<Option<PyVal>> {
        match self.attr(object, name, host) {
            Err(error) if error.exception_kind() == "AttributeError" => Ok(None),
            Ok(Some(value)) => self.copied(value).map(Some),
            other => other,
        }
    }

    fn attr(&mut self, object: &PyVal, name: &str, mut host: Host) -> Res<Option<PyVal>> {
        let PyVal::Handle(id) = object else {
            return self.plain_attr(object, name, host);
        };
        match self.heap.get(*id) {
            Some(HeapObj::Instance(obj)) => {
                let class = obj.class_id;
                let has = self.class(class).map_or(0, |c| c.has);
                if has & GETATTRIBUTE != 0 {
                    let args = vec![PyVal::text(name)];
                    match self.call_special(object, "__getattribute__", args, host.as_deref_mut()) {
                        Err(e) if e.exception_kind() == "AttributeError" => {}
                        other => return other,
                    }
                } else if let Some(value) = self.own_attr(*id, name, host.as_deref_mut())? {
                    return Ok(Some(value));
                }
                if has & Has::GETATTR != 0 && !name.starts_with("__") {
                    return self.call_special(object, "__getattr__", vec![PyVal::text(name)], host);
                }
                Ok(None)
            }
            Some(HeapObj::Class(_)) => self.attr_of_class(*id, name, host),
            Some(HeapObj::Native(NativeObjKind::Module {
                attrs,
                name: module,
            })) => Ok(match (attrs.get(name), name) {
                (Some(value), _) => Some(value.clone()),
                (None, "__name__") => Some(PyVal::text(module)),
                _ => return self.plain_attr(object, name, host),
            }),
            Some(HeapObj::Native(kind)) => {
                let kind = kind.clone();
                match name {
                    "__class__" => self.type_value(object).map(Some),
                    "__dict__" | "__name__" | "__doc__" | "__module__" => Ok(None),
                    _ => crate::bindings::get_native_attr(self, *id, kind, name, host).map(Some),
                }
            }
            Some(HeapObj::Lib(at)) => {
                let lib = &self.libs[*at as usize];
                match (lib.globals.get(name), name) {
                    (Some(value), _) => Ok(Some(value.clone())),
                    (None, "__name__") => Ok(Some(PyVal::text(lib.name))),
                    _ => self.plain_attr(object, name, host),
                }
            }
            Some(HeapObj::Super {
                class,
                receiver,
                kind,
            }) => {
                let (class, receiver, kind) = (*class, receiver.clone(), *kind);
                self.attr_of_super(class, &receiver, kind, name, host)
            }
            Some(HeapObj::Function(_)) => match self.func_attr(*id, name)? {
                Some(value) => Ok(Some(value)),
                None => self.plain_attr(object, name, host),
            },
            _ => self.plain_attr(object, name, host),
        }
    }

    /// The attribute of an object without its `__getattr__`.
    pub(crate) fn own_attr(&mut self, id: ObjId, name: &str, mut host: Host) -> Res<Option<PyVal>> {
        let Some(HeapObj::Instance(obj)) = self.heap.get(id) else {
            return Ok(None);
        };
        let (class, dict) = (obj.class_id, obj.dict);
        let object = PyVal::Handle(id);
        let has = self.class(class).map_or(0, |c| c.has);
        let mut found = None;
        if has & Has::DATA != 0 {
            found = self.type_attr(class, name);
            if let Some(value) = &found
                && self.is_data(value)
            {
                return self.bound(value.clone(), &object, class, host).map(Some);
            }
        }
        self.pay_names(id, name)?;
        if let Some(dict) = dict {
            if let Some(HeapObj::Dict(entries)) = self.heap.get(dict)
                && let Some((_, value)) = entries
                    .iter()
                    .find(|(k, _)| matches!(k, PyKey::Str(k) if k == name))
            {
                return Ok(Some(value.clone()));
            }
        } else if let Some(HeapObj::Instance(obj)) = self.heap.get(id)
            && let Some(value) = obj.attrs.get(name)
        {
            return Ok(Some(value.clone()));
        }
        if found.is_none() {
            found = self.type_attr(class, name);
        }
        if let Some(value) = found {
            return self.bound(value, &object, class, host).map(Some);
        }
        if let Some(value) = self.exception_attr(id, name)? {
            return Ok(Some(value));
        }
        match name {
            "__class__" => Ok(Some(PyVal::Handle(class))),
            "__dict__" if has & Has::SLOTS != 0 => Ok(None),
            "__dict__" => self.dict_of(id).map(Some),
            "__module__" | "__doc__" => self.attr_of_class(class, name, host),
            _ => {
                let inner = match self.heap.get(id) {
                    Some(HeapObj::Instance(PyInstance {
                        inner: Inner::Value(inner),
                        ..
                    })) => inner.clone(),
                    _ => return Ok(None),
                };
                match name.starts_with("__") {
                    true => Ok(None),
                    false => self.plain_attr(&inner, name, host.take()),
                }
            }
        }
    }

    /// Pays for the search of a name among very many or for a very long one.
    #[inline]
    fn pay_names(&mut self, id: ObjId, name: &str) -> Res<()> {
        let Some(HeapObj::Instance(obj)) = self.heap.get(id) else {
            return Ok(());
        };
        let many = match obj.dict.and_then(|dict| self.heap.get(dict)) {
            Some(HeapObj::Dict(entries)) => entries.len(),
            _ => obj.attrs.len(),
        };
        if many < 64 && name.len() <= LONG {
            return Ok(());
        }
        let many = many as u64;
        self.consume_fuel(many / 64 + many * name.len() as u64 / 32_768)
    }

    /// Whether it comes before the attributes of the object itself.
    fn is_data(&self, value: &PyVal) -> bool {
        match self.heap.of(value) {
            Some(HeapObj::Property(_)) => true,
            Some(HeapObj::Instance(obj)) => self.class_attr(obj.class_id, "__set__").is_some(),
            _ => false,
        }
    }

    /// The attributes as a dict, which the object uses from now on.
    pub(crate) fn dict_of(&mut self, id: ObjId) -> Res {
        let Some(HeapObj::Instance(obj)) = self.heap.get_mut(id) else {
            return Ok(PyVal::None);
        };
        if let Some(dict) = obj.dict {
            return Ok(PyVal::Handle(dict));
        }
        let attrs = std::mem::take(&mut obj.attrs);
        let one = |(k, v): &(Name, PyVal)| (PyKey::Str(k.to_string()), v.clone());
        let dict = self.alloc(HeapObj::Dict(attrs.iter().map(one).collect()))?;
        if let Some(HeapObj::Instance(obj)) = self.heap.get_mut(id) {
            obj.dict = Some(dict);
        }
        Ok(PyVal::Handle(dict))
    }

    /// The attributes of a class, as a new dict.
    fn dict_of_class(&mut self, id: ObjId) -> Res {
        let entries = self.class(id).map_or(Vec::new(), |class| {
            let one = |(k, v): &(Name, PyVal)| (PyKey::Str(k.to_string()), v.clone());
            class.attrs.iter().map(one).collect()
        });
        self.new_dict(entries)
    }

    fn attr_of_class(&mut self, id: ObjId, name: &str, host: Host) -> Res<Option<PyVal>> {
        let Some(class) = self.class(id) else {
            return Ok(None);
        };
        let (meta, plain) = (class.meta, class.meta == self.kind_id(Kind::Type));
        let object = PyVal::Handle(id);
        if !plain
            && let Some(value) = self.type_attr(meta, name)
            && self.is_data(&value)
        {
            return self.bound(value, &object, meta, host).map(Some);
        }
        let Some(class) = self.class(id) else {
            return Ok(None);
        };
        // The methods that all types have are found below: `int.__name__` is not a method.
        match name {
            "__name__" => return Ok(Some(PyVal::text(&*class.name))),
            "__qualname__" => return Ok(Some(PyVal::text(&*class.qualname))),
            "__module__" => return Ok(Some(PyVal::text(&*class.module))),
            "__mro__" => {
                let mro = class.mro.iter().map(|id| PyVal::Handle(*id));
                return Ok(Some(PyVal::tuple(mro.collect::<Vec<_>>())));
            }
            "__bases__" => {
                let bases = class.bases.iter().map(|id| PyVal::Handle(*id));
                return Ok(Some(PyVal::tuple(bases.collect::<Vec<_>>())));
            }
            "__base__" => {
                return Ok(Some(
                    class
                        .bases
                        .first()
                        .map_or(PyVal::None, |id| PyVal::Handle(*id)),
                ));
            }
            "__dict__" => return self.dict_of_class(id).map(Some),
            "__class__" => return Ok(Some(PyVal::Handle(meta))),
            "__doc__" => return Ok(Some(class.attrs.get(name).cloned().unwrap_or(PyVal::None))),
            "__annotations__" => {
                let own = class.attrs.get(name).cloned();
                return match own {
                    Some(own) => Ok(Some(own)),
                    None => self.new_dict(Vec::new()).map(Some),
                };
            }
            "__abstractmethods__" => {
                let names = self
                    .abstract_methods(id)
                    .into_iter()
                    .map(PyKey::Str)
                    .collect();
                return self
                    .new_obj(HeapObj::FrozenSet(Keys::members(names)))
                    .map(Some);
            }
            _ => {}
        }
        if let Some(value) = self.type_attr(id, name) {
            return Ok(Some(match self.heap.of(&value) {
                Some(HeapObj::StaticMethod(func)) => func.clone(),
                Some(HeapObj::ClassMethod(func)) => {
                    let func = func.clone();
                    self.for_class(func, id, host)?
                }
                Some(HeapObj::Instance(_)) if self.has_special(&value, "__get__") => {
                    let args = vec![PyVal::None, object];
                    self.call_special(&value, "__get__", args, host)?
                        .unwrap_or(PyVal::None)
                }
                _ => value,
            }));
        }
        if let Some(value) = self.type_attr(meta, name) {
            return self.bound(value, &object, meta, host).map(Some);
        }
        if !plain && !name.starts_with("__") {
            return self.call_special(&object, "__getattr__", vec![PyVal::text(name)], host);
        }
        Ok(None)
    }

    fn attr_of_super(
        &mut self,
        class: ObjId,
        receiver: &PyVal,
        kind: ObjId,
        name: &str,
        host: Host,
    ) -> Res<Option<PyVal>> {
        let mro = self.class(kind).map_or(Vec::new(), |c| c.mro.clone());
        let after = mro.iter().skip_while(|id| **id != class).skip(1);
        let mut found = after.filter_map(|id| self.class(*id)?.attrs.get(name).cloned());
        if let Some(value) = found.next() {
            // In a class method or a `__new__` the receiver is the class itself.
            let of_class = matches!(receiver, PyVal::Handle(id) if *id == kind);
            if of_class && !matches!(self.heap.of(&value), Some(HeapObj::ClassMethod(_))) {
                return Ok(Some(match self.heap.of(&value) {
                    Some(HeapObj::StaticMethod(func)) => func.clone(),
                    _ if self.kind_of(receiver) == Kind::Type
                        && self.class_of(receiver) == kind =>
                    {
                        self.bound(value, receiver, kind, host)?
                    }
                    _ => value,
                }));
            }
            return self.bound(value, receiver, kind, host).map(Some);
        }
        Ok(match name {
            "__class__" => Some(PyVal::Handle(self.kind_id(Kind::Super))),
            _ => None,
        })
    }

    fn func_attr(&mut self, id: ObjId, name: &str) -> Res<Option<PyVal>> {
        let Some(HeapObj::Function(f)) = self.heap.get(id) else {
            return Ok(None);
        };
        if let Some(value) = f.attrs.get(name) {
            return Ok(Some(value.clone()));
        }
        Ok(Some(match name {
            "__name__" => PyVal::text(&f.name),
            "__qualname__" => PyVal::text(f.qualname()),
            "__doc__" => f.code.doc.as_ref().map_or(PyVal::None, PyVal::text),
            "__module__" => PyVal::text(self.module_of(f.space)),
            "__defaults__" if f.defaults.is_empty() => PyVal::None,
            "__defaults__" => {
                self.check_depth(&f.defaults)?;
                PyVal::tuple(f.defaults.clone())
            }
            "__closure__" if f.cells.is_empty() => PyVal::None,
            "__closure__" => {
                let cells = f.cells.iter().map(|id| PyVal::Handle(*id));
                PyVal::tuple(cells.collect::<Vec<_>>())
            }
            "__kwdefaults__" => {
                let names = f.params.only_named.iter().zip(&f.named_defaults);
                let given = names.filter(|(_, v)| !v.is_unbound());
                let one = |(k, v): (&Name, &PyVal)| (PyKey::Str(k.to_string()), v.clone());
                let entries: Vec<(PyKey, PyVal)> = given.map(one).collect();
                match entries.is_empty() {
                    true => PyVal::None,
                    false => self.new_dict(entries)?,
                }
            }
            "__annotations__" => {
                let why = "plugins do not keep the annotations of functions";
                return Err(self.runtime_err("AttributeError", why));
            }
            "__dict__" => {
                let one = |(k, v): &(Name, PyVal)| (PyKey::Str(k.to_string()), v.clone());
                let own = |k: &str| {
                    ["__qualname__", "__module__", "__doc__", "__annotations__"].contains(&k)
                };
                let entries = f.attrs.iter().filter(|(k, _)| !own(k)).map(one).collect();
                self.new_dict(entries)?
            }
            "__code__" => {
                let names = f.params.positional.iter().map(|n| PyVal::text(&**n));
                let names: Vec<PyVal> = names.collect();
                let attrs = BTreeMap::from([
                    ("co_name".to_string(), PyVal::text(&f.name)),
                    ("co_filename".to_string(), PyVal::text(&*f.file)),
                    ("co_firstlineno".to_string(), PyVal::Int(f.line as i64)),
                    ("co_argcount".to_string(), PyVal::Int(names.len() as i64)),
                    ("co_varnames".to_string(), PyVal::tuple(names)),
                ]);
                self.new_obj(HeapObj::Native(NativeObjKind::Module {
                    name: "code".to_string(),
                    attrs,
                }))?
            }
            _ => return Ok(None),
        }))
    }

    pub(crate) fn module_of(&self, space: u32) -> &str {
        match space {
            0 => "__main__",
            n => self.libs[n as usize - 1].name,
        }
    }

    /// The attributes of everything that is no object of a class of the plugin.
    fn plain_attr(&mut self, object: &PyVal, name: &str, host: Host) -> Res<Option<PyVal>> {
        let class = self.class_of(object);
        if let Some(value) = self.type_attr(class, name) {
            return self.bound(value, object, class, host).map(Some);
        }
        let found = match (self.heap.of(object), name) {
            (_, "__class__") => return self.type_value(object).map(Some),
            (Some(HeapObj::BoundMethod { receiver, .. }), "__self__") => Some(receiver.clone()),
            (Some(HeapObj::BoundMethod { func, .. }), "__func__") => Some(func.clone()),
            (Some(HeapObj::BoundMethod { func, .. }), _) => {
                let func = func.clone();
                return self.attr(&func, name, host);
            }
            (Some(HeapObj::BoundBuiltin { receiver, .. }), "__self__") => Some(receiver.clone()),
            (
                Some(HeapObj::Builtin(native) | HeapObj::BoundBuiltin { native, .. }),
                "__name__" | "__qualname__",
            ) => Some(PyVal::text(native.short())),
            (Some(HeapObj::Builtin(native)), "__module__") => {
                let module = native.name.split_once('.').map_or("builtins", |(m, _)| m);
                Some(PyVal::text(module))
            }
            (Some(HeapObj::NativeFn(full)), "__name__" | "__qualname__") => {
                Some(PyVal::text(full.rsplit('.').next().unwrap_or(full)))
            }
            (Some(HeapObj::BoundNativeMethod { method, .. }), "__name__" | "__qualname__") => {
                Some(PyVal::text(method.rsplit('.').next().unwrap_or(method)))
            }
            (Some(HeapObj::BoundNativeMethod { receiver, .. }), "__self__") => {
                Some(receiver.clone())
            }
            (Some(HeapObj::Property(parts)), "fget") => Some(parts[0].clone()),
            (Some(HeapObj::Property(parts)), "fset") => Some(parts[1].clone()),
            (Some(HeapObj::Property(parts)), "fdel") => Some(parts[2].clone()),
            (Some(HeapObj::Property(parts)), "__doc__") if !parts[3].is_none() => {
                Some(parts[3].clone())
            }
            (Some(HeapObj::Property(parts)), "__doc__") => {
                let getter = parts[0].clone();
                return self.attr(&getter, name, host);
            }
            (Some(HeapObj::StaticMethod(func) | HeapObj::ClassMethod(func)), _) => {
                let func = func.clone();
                if matches!(name, "__func__" | "__wrapped__") {
                    return Ok(Some(func));
                }
                return self.attr(&func, name, host);
            }
            (Some(HeapObj::Range { start, .. }), "start") => Some(PyVal::Int(*start)),
            (Some(HeapObj::Range { stop, .. }), "stop") => Some(PyVal::Int(*stop)),
            (Some(HeapObj::Range { step, .. }), "step") => Some(PyVal::Int(*step)),
            (Some(HeapObj::Slice(parts)), "start") => Some(parts[0].clone()),
            (Some(HeapObj::Slice(parts)), "stop") => Some(parts[1].clone()),
            (Some(HeapObj::Slice(parts)), "step") => Some(parts[2].clone()),
            (Some(HeapObj::Deque { most, .. }), "maxlen") => {
                Some(most.map_or(PyVal::None, |n| PyVal::Int(n as i64)))
            }
            (Some(HeapObj::Generator(generator)), "__name__" | "__qualname__") => {
                Some(PyVal::text(&*generator.name))
            }
            (Some(HeapObj::Cell(value)), "cell_contents") => match value.is_unbound() {
                true => return Err(self.value_err("Cell is empty")),
                false => {
                    let value = value.clone();
                    Some(self.copied(value)?)
                }
            },
            (Some(HeapObj::Alias(alias)), "__origin__") => Some(alias.origin.clone()),
            (Some(HeapObj::Alias(alias)), "__args__") => {
                self.check_depth(&alias.args)?;
                Some(PyVal::tuple(alias.args.clone()))
            }
            (Some(HeapObj::Alias(alias)), _) if !alias.union => {
                let origin = alias.origin.clone();
                return self.attr(&origin, name, host);
            }
            (_, "real" | "numerator") if self.is_number(object) => Some(match object {
                PyVal::Bool(b) => PyVal::Int(i64::from(*b)),
                other => other.clone(),
            }),
            (_, "imag") if self.is_number(object) => Some(match object {
                PyVal::Float(_) => PyVal::Float(0.0),
                _ => PyVal::Int(0),
            }),
            (_, "denominator") if matches!(object, PyVal::Int(_) | PyVal::Bool(_)) => {
                Some(PyVal::Int(1))
            }
            (_, "__doc__") => Some(PyVal::None),
            _ => None,
        };
        Ok(found)
    }

    fn is_number(&self, value: &PyVal) -> bool {
        matches!(self.kind_of(value), Kind::Bool | Kind::Int | Kind::Float)
            && !matches!(self.heap.of(value), Some(HeapObj::Instance(_)))
    }

    pub(crate) fn set_attr(
        &mut self,
        object: &PyVal,
        name: &str,
        value: PyVal,
        host: Host,
    ) -> Res<()> {
        let PyVal::Handle(id) = object else {
            return Err(self.no_dict(object, name));
        };
        match self.heap.get(*id) {
            Some(HeapObj::Instance(obj)) => {
                let has = self.class(obj.class_id).map_or(0, |c| c.has);
                if has & Has::SETATTR != 0 {
                    let args = vec![PyVal::text(name), value];
                    self.call_special(object, "__setattr__", args, host)?;
                    return Ok(());
                }
                self.set_own_attr(*id, name, value, host)
            }
            Some(HeapObj::Class(class)) => {
                if class.native {
                    let of = class.name.clone();
                    let why = format!("cannot set '{name}' attribute of immutable type '{of}'");
                    return Err(self.type_err(why));
                }
                if class.meta != self.kind_id(Kind::Type) {
                    let args = vec![PyVal::text(name), value.clone()];
                    if self
                        .call_special(object, "__setattr__", args, host)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                self.set_class_attr(*id, name, value)
            }
            Some(HeapObj::Function(_)) => {
                if matches!(
                    name,
                    "__code__" | "__globals__" | "__closure__" | "__kwdefaults__"
                ) {
                    let why = format!("'{name}' of a function cannot be set in plugins");
                    return Err(self.runtime_err("AttributeError", why));
                }
                self.grow(24 + name.len() + value.approx_size())?;
                let Some(HeapObj::Function(f)) = self.heap.get_mut(*id) else {
                    return Ok(());
                };
                match (name, &value) {
                    ("__name__", PyVal::Str(text)) => f.name.clone_from(text),
                    ("__defaults__", PyVal::Tuple(items)) => f.defaults = items.to_vec(),
                    _ => f.attrs.put(name, value),
                }
                Ok(())
            }
            Some(HeapObj::Lib(at)) => {
                let at = *at as usize;
                self.libs[at].globals.insert(name.to_string(), value);
                Ok(())
            }
            Some(HeapObj::Native(NativeObjKind::Module { name: module, .. })) => {
                let why = format!("the attribute '{name}' of module '{module}' cannot be changed");
                Err(self.runtime_err("AttributeError", why))
            }
            Some(HeapObj::Native(_)) => {
                let mut host = host;
                let value = self.lowered(value, host.as_deref_mut())?;
                let result = crate::bindings::set_native_attr(self, *id, name, value, host);
                self.shown.clear();
                self.truths.clear();
                result
            }
            _ => Err(self.no_dict(object, name)),
        }
    }

    fn no_dict(&self, object: &PyVal, name: &str) -> PyError {
        let of = self.type_name(object);
        let why = format!(
            "'{of}' object has no attribute '{name}' and no __dict__ for setting new attributes"
        );
        self.runtime_err("AttributeError", why)
    }

    /// Sets it without asking a `__setattr__`.
    pub(crate) fn set_own_attr(
        &mut self,
        id: ObjId,
        name: &str,
        value: PyVal,
        host: Host,
    ) -> Res<()> {
        let object = PyVal::Handle(id);
        let Some(HeapObj::Instance(obj)) = self.heap.get(id) else {
            return Err(self.no_dict(&object, name));
        };
        let (class, dict) = (obj.class_id, obj.dict);
        let has = self.class(class).map_or(0, |c| c.has);
        if has & Has::DATA != 0
            && let Some(found) = self.type_attr(class, name)
        {
            match self.heap.of(&found) {
                Some(HeapObj::Property(parts)) => {
                    let setter = parts[1].clone();
                    if setter.is_none() {
                        return Err(self.no_property(&found, &object, class, "setter"));
                    }
                    self.call(&setter, Args::of(vec![object, value]), host)?;
                    return Ok(());
                }
                Some(HeapObj::Instance(_)) if self.has_special(&found, "__set__") => {
                    self.call_special(&found, "__set__", vec![object, value], host)?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if name == "__class__" {
            return self.change_class(id, &value);
        }
        if name == "__dict__" {
            let PyVal::Handle(dict) = value else {
                return Err(self.type_err("__dict__ must be set to a dictionary"));
            };
            if let Some(HeapObj::Instance(obj)) = self.heap.get_mut(id) {
                obj.dict = Some(dict);
            }
            return Ok(());
        }
        if self.set_exception_attr(id, name, &value)? {
            return Ok(());
        }
        if has & Has::SLOTS != 0 && !self.has_slot(class, name) {
            return Err(match self.type_attr(class, name) {
                Some(_) => {
                    let of = self.class_name(class);
                    let why = format!("'{of}' object attribute '{name}' is read-only");
                    self.runtime_err("AttributeError", why)
                }
                None => self.no_dict(&object, name),
            });
        }
        if let Some(dict) = dict {
            return self.set_item(&PyVal::Handle(dict), PyVal::text(name), value, None);
        }
        let added = 24 + name.len() + value.approx_size();
        if added > 128 {
            self.made(added)?;
        }
        self.pay_names(id, name)?;
        if let Some(HeapObj::Instance(obj)) = self.heap.get_mut(id) {
            match obj.attrs.replace(name, value) {
                Ok(old) => {
                    let old = 24 + name.len() + old.approx_size();
                    self.heap.shrink(old);
                    self.heap.grow(added);
                }
                Err(value) => {
                    obj.attrs.put(name, value);
                    self.grow(added)?;
                }
            }
        }
        Ok(())
    }

    fn has_slot(&self, class: ObjId, name: &str) -> bool {
        let mro = self.class(class).map_or(&[][..], |c| &c.mro);
        mro.iter().filter_map(|id| self.class(*id)).any(|c| {
            let names = match c.attrs.get("__slots__") {
                Some(PyVal::Str(one)) => return one == name,
                Some(PyVal::Tuple(names)) => &names[..],
                Some(list) => match self.heap.of(list) {
                    Some(HeapObj::List(names)) => &names[..],
                    _ => return false,
                },
                None => return false,
            };
            names.iter().any(|n| {
                n.as_str().is_some_and(|n| {
                    n == name || crate::scope::mangled(Some(&c.name), n).is_some_and(|n| n == name)
                })
            })
        })
    }

    pub(crate) fn set_class_attr(&mut self, id: ObjId, name: &str, value: PyVal) -> Res<()> {
        self.grow(24 + name.len() + value.approx_size())?;
        if let Some(HeapObj::Class(class)) = self.heap.get_mut(id) {
            match (name, &value) {
                ("__name__", PyVal::Str(text)) => class.name = text.as_str().into(),
                ("__qualname__", PyVal::Str(text)) => class.qualname = text.as_str().into(),
                ("__module__", PyVal::Str(text)) => class.module = text.as_str().into(),
                _ => class.attrs.put(name, value),
            }
        }
        self.found.forget();
        self.update_flags(id);
        Ok(())
    }

    /// Finds out anew what the class and those derived from it have.
    fn update_flags(&mut self, id: ObjId) {
        for at in 0..self.heap.slots() {
            let class = ObjId(at);
            if self
                .class(class)
                .is_some_and(|c| !c.native && c.mro.contains(&id))
            {
                let has = self.flags(class);
                if let Some(HeapObj::Class(class)) = self.heap.get_mut(class) {
                    class.has = has;
                }
            }
        }
    }

    pub(crate) fn del_attr(&mut self, object: &PyVal, name: &str, host: Host) -> Res<()> {
        if let Some(HeapObj::Instance(obj)) = self.heap.of(object)
            && self
                .class(obj.class_id)
                .is_some_and(|c| c.has & Has::DELATTR != 0)
        {
            self.call_special(object, "__delattr__", vec![PyVal::text(name)], host)?;
            return Ok(());
        }
        self.del_own_attr(object, name, host)
    }

    /// `object.__class__ = class`.
    fn change_class(&mut self, id: ObjId, new: &PyVal) -> Res<()> {
        let Some(HeapObj::Class(class)) = self.heap.of(new) else {
            let of = self.type_name(new);
            let why = format!("__class__ must be set to a class, not '{of}' object");
            return Err(self.type_err(why));
        };
        let (new, name, base, slots) = match new {
            PyVal::Handle(new) => (*new, class.name.clone(), class.base, class.has & Has::SLOTS),
            _ => return Ok(()),
        };
        let native = class.native;
        let old = self.class_of(&PyVal::Handle(id));
        let old = self
            .class(old)
            .map(|c| (c.name.clone(), c.base, c.has & Has::SLOTS));
        let (was, old_base, old_slots) = old.unwrap_or((name.clone(), base, slots));
        if native {
            let why =
                "__class__ assignment only supported for mutable types or ModuleType subclasses";
            return Err(self.type_err(why));
        }
        if (base, slots) != (old_base, old_slots) {
            let why = format!("__class__ assignment: '{name}' object layout differs from '{was}'");
            return Err(self.type_err(why));
        }
        if let Some(HeapObj::Instance(obj)) = self.heap.get_mut(id) {
            obj.class_id = new;
        }
        Ok(())
    }

    pub(crate) fn del_own_attr(&mut self, object: &PyVal, name: &str, host: Host) -> Res<()> {
        let PyVal::Handle(id) = object else {
            return Err(self.no_attr(object, name));
        };
        let class = self.class_of(object);
        // A property or another descriptor comes before the object's own attributes.
        if let Some(HeapObj::Instance(_)) = self.heap.get(*id)
            && self.class(class).is_some_and(|c| c.has & Has::DATA != 0)
            && let Some(found) = self.type_attr(class, name)
        {
            if let Some(HeapObj::Property(parts)) = self.heap.of(&found) {
                let deleter = parts[2].clone();
                if deleter.is_none() {
                    return Err(self.no_property(&found, object, class, "deleter"));
                }
                self.call1(&deleter, object.clone(), host)?;
                return Ok(());
            }
            if self.has_special(&found, "__delete__") {
                self.call_special(&found, "__delete__", vec![object.clone()], host)?;
                return Ok(());
            }
            if self.has_special(&found, "__set__") {
                return Err(self.runtime_err("AttributeError", "__delete__"));
            }
        }
        match self.heap.get_mut(*id) {
            Some(HeapObj::Instance(obj)) => {
                if let Some(dict) = obj.dict {
                    let missing = self.no_attr(object, name);
                    let gone = self.del_item(&PyVal::Handle(dict), &PyVal::text(name), None);
                    return gone.map_err(|_| missing);
                }
                if let Some(old) = obj.attrs.remove(name) {
                    self.heap.shrink(24 + name.len() + old.approx_size());
                    return Ok(());
                }
                Err(self.no_attr(object, name))
            }
            Some(HeapObj::Class(own)) if !own.native => {
                if own.attrs.remove(name).is_none() {
                    return Err(self.no_attr(object, name));
                }
                self.found.forget();
                self.update_flags(*id);
                Ok(())
            }
            Some(HeapObj::Function(f)) => match f.attrs.remove(name) {
                Some(_) => Ok(()),
                None => Err(self.no_attr(object, name)),
            },
            _ => Err(self.no_attr(object, name)),
        }
    }

    // Steps with an attribute

    #[inline(never)]
    pub(crate) fn attr_step(&mut self, name: &Name, host: Host) -> Res<Next> {
        if let Some(PyVal::Handle(id)) = self.stack.last()
            && let Some(HeapObj::Instance(obj)) = self.heap.get(*id)
            && obj.dict.is_none()
        {
            let (id, class) = (*id, obj.class_id);
            let has = self.class(class).map_or(0, |c| c.has);
            if has & (Has::DATA | GETATTRIBUTE) == 0 {
                if let Some(at) = obj.attrs.place(name) {
                    let value = obj.attrs.at(at).clone();
                    let value = self.copied(value)?;
                    let top = self.stack.len() - 1;
                    self.stack[top] = value;
                    return Ok(Next::Same);
                }
            } else if has & GETATTRIBUTE == 0
                && let Some(found) = self.type_attr(class, name)
                && let Some(HeapObj::Property(parts)) = self.heap.of(&found)
                && matches!(self.heap.of(&parts[0]), Some(HeapObj::Function(_)))
            {
                // A property runs as any other function.
                let getter = parts[0].clone();
                self.stack.pop();
                self.stack.extend([getter, PyVal::Handle(id)]);
                return self.call_step(0, None, host);
            }
        }
        let object = self.pop();
        let value = self.get_attr(&object, name, host)?;
        self.push(value);
        Ok(Next::Same)
    }

    /// `object -> function object`, or `value nothing`.
    #[inline(never)]
    pub(crate) fn method_step(&mut self, name: &Name, host: Host) -> Res<()> {
        let object = self.pop();
        let class = match self.heap.of(&object) {
            Some(HeapObj::Instance(obj)) => {
                let plain = obj.dict.is_none() && obj.attrs.place(name).is_none();
                let class = obj.class_id;
                let has = self.class(class).map_or(0, |c| c.has);
                (plain && has & GETATTRIBUTE == 0).then_some(class)
            }
            Some(
                HeapObj::Class(_)
                | HeapObj::Native(_)
                | HeapObj::Lib(_)
                | HeapObj::Super { .. }
                | HeapObj::Function(_),
            ) => None,
            _ => Some(self.class_of(&object)),
        };
        if let Some(class) = class
            && let Some(found) = self.type_attr(class, name)
        {
            let method = match self.heap.of(&found) {
                Some(HeapObj::Function(_)) => true,
                Some(HeapObj::Builtin(native)) => native.method,
                _ => false,
            };
            if method {
                self.push(found);
                self.push(object);
                return Ok(());
            }
        }
        let value = self.get_attr(&object, name, host)?;
        self.push(value);
        self.push(UNBOUND);
        Ok(())
    }

    // Classes

    /// Runs the body of a class and makes the class.
    pub(crate) fn build_class(
        &mut self,
        name: Name,
        body: PyVal,
        bases: PyVal,
        named: PyVal,
        mut host: Host,
    ) -> Res {
        let mut given = Vec::new();
        for base in self.to_vec(&bases)? {
            if !matches!(self.heap.of(&base), Some(HeapObj::Class(_)))
                && let Some(entries) = self.try_attr(&base, "__mro_entries__", None)?
            {
                let args = Args::of(vec![bases.clone()]);
                let instead = self.call(&entries, args, host.as_deref_mut())?;
                given.extend(self.to_vec(&instead)?);
                continue;
            }
            match self.heap.of(&base) {
                Some(HeapObj::Class(_)) => given.push(base),
                // `class A(Generic[T])`, `class A(List[int])`.
                Some(HeapObj::Alias(alias)) if !alias.union => given.push(alias.origin.clone()),
                Some(HeapObj::NativeFn(_)) => {
                    let of = self.attr(&base, "__name__", None)?;
                    let of = of.map_or(String::new(), |n| self.val_to_str(&n));
                    let why = format!("type '{of}' is not an acceptable base type");
                    return Err(self.type_err(why));
                }
                _ => {
                    let of = self.type_name(&base);
                    let why = format!("a class can only be derived from classes, not from '{of}'");
                    return Err(self.type_err(why));
                }
            }
        }
        let mut words = match self.heap.of(&named) {
            Some(HeapObj::Dict(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        let own = |k: &PyKey| matches!(k, PyKey::Str(k) if k == "metaclass");
        let at = words.iter().position(|(k, _)| own(k));
        let mut meta = match at.map(|at| words.remove(at).1) {
            Some(PyVal::Handle(id)) if self.class(id).is_some() => id,
            Some(_) => return Err(self.type_err("the metaclass is no class")),
            None => self.kind_id(Kind::Type),
        };
        for base in &given {
            let of = self.class_of(base);
            if self.is_subclass(of, meta) {
                meta = of;
            } else if !self.is_subclass(meta, of) {
                let why = "metaclass conflict: the metaclass of a derived class must be a \
                           (non-strict) subclass of the metaclasses of all its bases";
                return Err(self.type_err(why));
            }
        }
        let Some(HeapObj::Function(f)) = self.heap.of(&body) else {
            return Err(self.type_err("a class without a body"));
        };
        let (code, space, cells) = (Arc::clone(&f.code), f.space, f.cells.clone());
        let mut attrs = Attrs::default();
        attrs.put("__module__", PyVal::text(self.module_of(space)));
        attrs.put("__qualname__", PyVal::text(&**code.qualname));
        if let Some(doc) = &code.doc {
            attrs.put("__doc__", PyVal::text(doc));
        }
        let names = self.alloc(HeapObj::Names(attrs))?;
        let start = self.stack.len();
        // They stay on the stack while the body runs.
        self.stack.push(PyVal::tuple(given.clone()));
        self.stack.push(PyVal::tuple(
            words.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
        ));
        let base = self.stack.len();
        self.stack.extend(cells.iter().map(|c| PyVal::Handle(*c)));
        self.stack.resize(base + code.locals.len(), UNBOUND);
        let frame = crate::run::Frame {
            code,
            pc: 0,
            start: start as u32,
            base: base as u32,
            space,
            names: Some(names),
            ret: crate::run::Ret::Out,
            outer: None,
        };
        self.push_frame(frame)?;
        let cell = self.run_nested(host.as_deref_mut())?;
        let mut attrs = match self.heap.get_mut(names) {
            Some(HeapObj::Names(attrs)) => std::mem::take(attrs),
            _ => Attrs::default(),
        };
        if !cell.is_none() {
            attrs.put("__classcell__", cell);
        }
        if meta == self.kind_id(Kind::Type) {
            return self.make_class(name, given, attrs, meta, words, host);
        }
        let one = |(k, v): &(Name, PyVal)| (PyKey::Str(k.to_string()), v.clone());
        let space = self.new_dict(attrs.iter().map(one).collect())?;
        let word = |(k, v): (PyKey, PyVal)| match k {
            PyKey::Str(k) => Some((Name::from(k), v)),
            _ => None,
        };
        let args = Args {
            pos: vec![PyVal::text(&*name), PyVal::tuple(given), space],
            named: words.into_iter().filter_map(word).collect(),
        };
        self.construct(meta, args, host)
    }

    /// `type(name, bases, attributes)`.
    pub(crate) fn make_class(
        &mut self,
        name: Name,
        bases: Vec<PyVal>,
        mut attrs: Attrs,
        meta: ObjId,
        words: Vec<(PyKey, PyVal)>,
        mut host: Host,
    ) -> Res {
        let object = self.kind_id(Kind::Object);
        let mut parents: Vec<ObjId> = Vec::new();
        for base in &bases {
            let PyVal::Handle(id) = base else { continue };
            if parents.contains(id) {
                let of = self.class_name(*id);
                return Err(self.type_err(format!("duplicate base class {of}")));
            }
            parents.push(*id);
        }
        if parents.is_empty() {
            parents.push(object);
        }
        let mut base = Kind::Object;
        for id in &parents {
            let Some(class) = self.class(*id) else {
                continue;
            };
            use Kind as K;
            let closed = matches!(
                class.base,
                K::Bool
                    | K::None
                    | K::Function
                    | K::Method
                    | K::Builtin
                    | K::BuiltinMethod
                    | K::Range
                    | K::Slice
                    | K::Generator
                    | K::Ellipsis
                    | K::NotImplemented
                    | K::Keys
                    | K::Values
                    | K::Items
                    | K::Alias
                    | K::Union
                    | K::Cell
                    | K::Game
                    | K::Module
                    | K::Zip
                    | K::Map
                    | K::Filter
                    | K::Enumerate
                    | K::Reversed
                    | K::Iterator
                    | K::Property
                    | K::StaticMethod
                    | K::ClassMethod
                    | K::Super
            );
            if closed {
                let why = format!("type '{}' is not an acceptable base type", class.name);
                return Err(self.type_err(why));
            }
            if class.base != Kind::Object && base != Kind::Object && class.base != base {
                return Err(self.type_err("multiple bases have instance lay-out conflict"));
            }
            if class.base != Kind::Object {
                base = class.base;
            }
        }
        let mro = self.linear(&parents)?;
        let cell = attrs.remove("__classcell__");
        let mut take = |name: &str| match attrs.remove(name) {
            Some(PyVal::Str(text)) => Some(Name::from(text)),
            _ => None,
        };
        let module = take("__module__").unwrap_or_else(|| "__main__".into());
        let qualname = take("__qualname__").unwrap_or_else(|| name.clone());
        // Both are class methods without being called so.
        for (name, wrap) in [
            ("__init_subclass__", true),
            ("__class_getitem__", true),
            ("__new__", false),
        ] {
            let Some(func) = attrs.get(name).cloned() else {
                continue;
            };
            if matches!(self.heap.of(&func), Some(HeapObj::Function(_))) {
                let func = self.new_obj(match wrap {
                    true => HeapObj::ClassMethod(func),
                    false => HeapObj::StaticMethod(func),
                })?;
                attrs.put(name, func);
            }
        }
        let class = PyClass {
            name,
            qualname,
            module,
            bases: parents.clone(),
            mro: Vec::new(),
            meta,
            attrs,
            base,
            native: false,
            has: 0,
        };
        let id = self.alloc(HeapObj::Class(Box::new(class)))?;
        if let Some(HeapObj::Class(class)) = self.heap.get_mut(id) {
            class.mro = std::iter::once(id).chain(mro).collect();
        }
        let has = self.flags(id);
        if let Some(HeapObj::Class(class)) = self.heap.get_mut(id) {
            class.has = has;
        }
        let value = PyVal::Handle(id);
        if let Some(PyVal::Handle(cell)) = cell
            && let Some(HeapObj::Cell(place)) = self.heap.get_mut(cell)
        {
            *place = value.clone();
        }
        self.found.forget();
        let named: Vec<(Name, PyVal)> = self.class(id).map_or(Vec::new(), |c| {
            let object = |v: &PyVal| matches!(self.heap.of(v), Some(HeapObj::Instance(_)));
            c.attrs.iter().filter(|(_, v)| object(v)).cloned().collect()
        });
        for (name, part) in named {
            let args = vec![value.clone(), PyVal::text(&*name)];
            self.call_special(&part, "__set_name__", args, host.as_deref_mut())?;
        }
        let parent = HeapObj::Super {
            class: id,
            receiver: value.clone(),
            kind: id,
        };
        let parent = self.new_obj(parent)?;
        let init = self.get_attr(&parent, "__init_subclass__", host.as_deref_mut())?;
        let word = |(k, v): (PyKey, PyVal)| match k {
            PyKey::Str(k) => Some((Name::from(k), v)),
            _ => None,
        };
        let args = Args {
            pos: Vec::new(),
            named: words.into_iter().filter_map(word).collect(),
        };
        self.call(&init, args, host).map_err(|error| {
            let why = "__init_subclass__() takes no keyword arguments";
            if error.message_text() != why {
                return error;
            }
            let of = self
                .class(id)
                .map_or(String::new(), |c| c.qualname.to_string());
            self.type_err(format!("{of}.{why}"))
        })?;
        Ok(value)
    }

    /// The order in which attributes are looked for in the classes above, by the rule C3.
    fn linear(&self, parents: &[ObjId]) -> Res<Vec<ObjId>> {
        let mro = |id: &ObjId| self.class(*id).map_or(vec![*id], |c| c.mro.clone());
        let mut rows: Vec<Vec<ObjId>> = parents.iter().map(mro).collect();
        rows.push(parents.to_vec());
        let mut out = Vec::new();
        loop {
            rows.retain(|row| !row.is_empty());
            if rows.is_empty() {
                return Ok(out);
            }
            let free = |id: &ObjId| !rows.iter().any(|row| row[1..].contains(id));
            let Some(next) = rows.iter().map(|row| row[0]).find(|id| free(id)) else {
                let names: Vec<String> = parents.iter().map(|id| self.class_name(*id)).collect();
                let why = format!(
                    "Cannot create a consistent method resolution order (MRO) for bases {}",
                    names.join(", ")
                );
                return Err(self.type_err(why));
            };
            if out.len() >= MOST_CLASSES {
                let why = format!("a class has more than {MOST_CLASSES} classes above it");
                return Err(self.type_err(why));
            }
            out.push(next);
            rows.iter_mut().for_each(|row| {
                if row[0] == next {
                    row.remove(0);
                }
            });
        }
    }

    /// See [`Has`].
    fn flags(&self, id: ObjId) -> u16 {
        let Some(own) = self.class(id) else {
            return 0;
        };
        let mut has = 0;
        let mut hash = None;
        let mut slots = true;
        for class in own.mro.iter().filter_map(|id| self.class(*id)) {
            if class.native {
                // Lists and dicts cannot be keys, whatever is made of them.
                let open = matches!(
                    class.base,
                    Kind::List | Kind::Dict | Kind::Set | Kind::Deque
                );
                if open {
                    hash.get_or_insert(Has::NO_HASH);
                }
                continue;
            }
            slots &= class.attrs.get("__slots__").is_some();
            let mut eq = false;
            let mut own_hash = None;
            for (name, value) in class.attrs.iter() {
                has |= match &**name {
                    "__getattr__" => Has::GETATTR,
                    "__getattribute__" => GETATTRIBUTE,
                    "__setattr__" => Has::SETATTR,
                    "__delattr__" => Has::DELATTR,
                    "__str__" | "__repr__" | "__format__" => Has::TEXT,
                    "__getitem__" | "__setitem__" | "__delitem__" | "__iter__" | "__len__"
                    | "__contains__" | "__missing__" | "__next__" | "__reversed__" => Has::ITEMS,
                    "__new__" => Has::NEW,
                    "__eq__" => {
                        eq = true;
                        Has::EQ
                    }
                    "__hash__" => {
                        own_hash = Some(if value.is_none() {
                            Has::NO_HASH
                        } else {
                            Has::HASH
                        });
                        0
                    }
                    _ => match self.heap.of(value) {
                        Some(HeapObj::Property(_)) => Has::DATA,
                        Some(HeapObj::Instance(obj)) => {
                            let set = self.class_attr(obj.class_id, "__set__").is_some();
                            if set { Has::DATA } else { 0 }
                        }
                        _ => 0,
                    },
                };
            }
            let own_hash = own_hash.or(eq.then_some(Has::NO_HASH));
            hash = hash.or(own_hash);
        }
        has |= hash.unwrap_or(0);
        if slots {
            has |= Has::SLOTS;
        }
        let meta = self.class(own.meta);
        let abc = meta.is_some_and(|m| {
            let mut all = m.mro.iter().filter_map(|id| self.class(*id));
            all.any(|c| &*c.name == "ABCMeta")
        });
        if abc {
            has |= ABC;
            if !self.abstract_methods(id).is_empty() {
                has |= Has::ABSTRACT;
            }
        }
        has
    }

    fn is_abstract(&self, value: &PyVal) -> bool {
        match self.heap.of(value) {
            Some(HeapObj::Function(f)) => f.attrs.get("__isabstractmethod__").is_some(),
            Some(HeapObj::Property(parts)) => parts[..3].iter().any(|f| self.is_abstract(f)),
            Some(HeapObj::StaticMethod(f) | HeapObj::ClassMethod(f)) => self.is_abstract(f),
            _ => false,
        }
    }

    pub(crate) fn abstract_methods(&self, id: ObjId) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mro = self.class(id).map_or(&[][..], |c| &c.mro);
        for class in mro
            .iter()
            .filter_map(|id| self.class(*id))
            .filter(|c| !c.native)
        {
            for (name, value) in class.attrs.iter() {
                if self.is_abstract(value)
                    && !out.iter().any(|n| **n == **name)
                    && self
                        .class_attr(id, name)
                        .is_some_and(|v| self.is_abstract(&v))
                {
                    out.push(name.to_string());
                }
            }
        }
        out.sort();
        out
    }

    /// Calls a class.
    pub(crate) fn construct(&mut self, id: ObjId, args: Args, mut host: Host) -> Res {
        let Some(class) = self.class(id) else {
            return Err(self.type_err("a class is needed"));
        };
        if class.native {
            return self.make_native(id, args, host);
        }
        let meta = class.meta;
        if meta != self.kind_id(Kind::Type) {
            let value = PyVal::Handle(id);
            if let Some(func) = self.special(&value, "__call__") {
                let func = self.bound(func, &value, meta, None)?;
                return self.call(&func, args, host.take());
            }
        }
        self.construct_plain(id, args, host)
    }

    pub(crate) fn construct_plain(&mut self, id: ObjId, args: Args, mut host: Host) -> Res {
        let Some(class) = self.class(id) else {
            return Err(self.type_err("a class is needed"));
        };
        let (has, base, name) = (class.has, class.base, class.name.clone());
        if has & Has::ABSTRACT != 0 {
            let names = self.abstract_methods(id);
            let s = if names.len() == 1 { "" } else { "s" };
            let names: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
            let why = format!(
                "Can't instantiate abstract class {name} without an implementation for abstract \
                 method{s} {}",
                names.join(", ")
            );
            return Err(self.type_err(why));
        }
        let init = self.type_attr(id, "__init__");
        let init = init.filter(|f| !matches!(self.heap.of(f), Some(HeapObj::Builtin(_))));
        let object = if has & Has::NEW != 0 {
            let new = self
                .attr_of_class(id, "__new__", None)?
                .unwrap_or(PyVal::None);
            let mut pos = vec![PyVal::Handle(id)];
            pos.extend(args.pos.iter().cloned());
            let all = Args {
                pos,
                named: args.named.clone(),
            };
            let object = self.call(&new, all, host.as_deref_mut())?;
            if !self.is_subclass(self.class_of(&object), id) {
                return Ok(object);
            }
            object
        } else {
            match base {
                Kind::Type => {
                    return self.new_type(id, args, host);
                }
                Kind::Object if init.is_none() && !args.is_empty() => {
                    return Err(self.type_err(format!("{name}() takes no arguments")));
                }
                Kind::Exception if init.is_none() && !args.named.is_empty() => {
                    return Err(self.type_err(format!("{name}() takes no keyword arguments")));
                }
                _ => {}
            }
            self.new_instance_of(id, &args, host.as_deref_mut())?
        };
        match init {
            Some(init) => {
                let init = self.bound(init, &object, id, None)?;
                let value = self.call(&init, args, host)?;
                if !value.is_none() {
                    let of = self.type_name(&value);
                    let why = format!("__init__() should return None, not '{of}'");
                    return Err(self.type_err(why));
                }
            }
            None if matches!(base, Kind::List | Kind::Dict | Kind::Set | Kind::Deque) => {
                self.fill_inner(&object, args, host)?;
            }
            None => {}
        }
        Ok(object)
    }

    /// `type.__new__` for a class of classes, then its `__init__`.
    fn new_type(&mut self, meta: ObjId, args: Args, mut host: Host) -> Res {
        let class = self.type_new(meta, args.clone(), host.as_deref_mut())?;
        self.init_type(meta, &class, args, host)?;
        Ok(class)
    }

    fn init_type(&mut self, meta: ObjId, class: &PyVal, args: Args, host: Host) -> Res<()> {
        if let Some(init) = self.type_attr(meta, "__init__")
            && matches!(self.heap.of(&init), Some(HeapObj::Function(_)))
        {
            let init = self.bound(init, class, meta, None)?;
            self.call(&init, args, host)?;
        }
        Ok(())
    }

    /// `type(name, bases, attributes)` with a class for the class.
    pub(crate) fn type_new(&mut self, meta: ObjId, args: Args, host: Host) -> Res {
        let Args { pos, named } = args;
        let [PyVal::Str(name), PyVal::Tuple(bases), space] = &pos[..] else {
            return Err(self.type_err("type() takes 1 or 3 arguments"));
        };
        let mut attrs = Attrs::default();
        let Some(HeapObj::Dict(entries)) = self.heap.of(space) else {
            let of = self.type_name(space);
            let why = format!("type.__new__() argument 3 must be dict, not {of}");
            return Err(self.type_err(why));
        };
        for (key, value) in entries {
            if let PyKey::Str(key) = key {
                attrs.put(key, value.clone());
            }
        }
        for base in bases {
            if !matches!(self.heap.of(base), Some(HeapObj::Class(_))) {
                return Err(self.type_err("bases must be types"));
            }
        }
        let words = named
            .into_iter()
            .map(|(k, v)| (PyKey::Str(k.to_string()), v))
            .collect();
        self.make_class(
            name.as_str().into(),
            bases.to_vec(),
            attrs,
            meta,
            words,
            host,
        )
    }

    /// An object of a class without any `__init__`.
    pub(crate) fn new_instance(&mut self, class: ObjId, args: &[PyVal]) -> Res {
        let exception = self.class(class).is_some_and(|c| c.base == Kind::Exception);
        let inner = match exception {
            true => self.exc_data(args.to_vec()),
            false => match self.class(class).map_or(Kind::Object, |c| c.base) {
                Kind::Object => Inner::None,
                _ => return self.new_instance_of(class, &Args::of(args.to_vec()), None),
            },
        };
        self.new_obj(HeapObj::Instance(PyInstance {
            class_id: class,
            attrs: Attrs::default(),
            dict: None,
            inner,
        }))
    }

    pub(crate) fn new_instance_of(&mut self, class: ObjId, args: &Args, host: Host) -> Res {
        let base = self.class(class).map_or(Kind::Object, |c| c.base);
        let inner = match base {
            Kind::Object => Inner::None,
            Kind::Exception => self.exc_data(args.pos.clone()),
            Kind::List => Inner::Value(self.new_list(Vec::new())?),
            Kind::Dict => Inner::Value(self.new_dict(Vec::new())?),
            Kind::Set => Inner::Value(self.new_obj(HeapObj::Set(Vec::new()))?),
            Kind::Deque => Inner::Value(self.new_obj(HeapObj::Deque {
                items: Default::default(),
                most: None,
                changes: 0,
            })?),
            kind => {
                let made = self.make_native(self.kind_id(kind), args.clone(), host)?;
                Inner::Value(self.plain(made))
            }
        };
        self.new_obj(HeapObj::Instance(PyInstance {
            class_id: class,
            attrs: Attrs::default(),
            dict: None,
            inner,
        }))
    }

    /// The value in an object of a class derived from `int`, `list`...; else the value itself.
    pub(crate) fn plain(&self, value: PyVal) -> PyVal {
        match self.heap.of(&value) {
            Some(HeapObj::Instance(PyInstance {
                inner: Inner::Value(inner),
                ..
            })) => inner.clone(),
            _ => value,
        }
    }

    // Texts

    /// `str(value)` of a value whose texts are known.
    pub fn val_to_str(&self, val: &PyVal) -> String {
        let mut out = String::new();
        self.write(val, false, &mut Vec::new(), &mut out);
        out
    }

    pub fn val_to_repr(&self, val: &PyVal) -> String {
        let mut out = String::new();
        self.write(val, true, &mut Vec::new(), &mut out);
        out
    }

    /// `str(value)` or `repr(value)`.
    pub(crate) fn text_of(&mut self, value: &PyVal, repr: bool, host: Host) -> Res<String> {
        match value {
            PyVal::Str(text) if !repr => return Ok(text.clone()),
            PyVal::Int(n) => return Ok(n.to_string()),
            _ => {}
        }
        let before = std::mem::take(&mut self.shown);
        let result = self.prepare(value, repr, host).and_then(|()| {
            let mut out = String::new();
            self.write(value, repr, &mut Vec::new(), &mut out);
            self.consume_fuel(out.len() as u64 / 1024)?;
            match out.len() > MAX_STR_LEN {
                true => Err(self.too_long(out.len())),
                false => Ok(out),
            }
        });
        self.shown = before;
        result
    }

    /// Asks the objects in a value for their texts, for [`write`](Self::write).
    pub(crate) fn prepare(&mut self, value: &PyVal, repr: bool, mut host: Host) -> Res<()> {
        if !matches!(value, PyVal::Handle(_) | PyVal::Tuple(_)) {
            return Ok(());
        }
        let mut asks = Vec::new();
        let mut steps = 0;
        self.who_to_ask(value, repr, 0, &mut asks, &mut steps);
        self.consume_fuel(steps / 32)?;
        let mut new = HashMap::new();
        for (id, repr) in asks {
            if new.contains_key(&(id, repr)) {
                continue;
            }
            let before = std::mem::take(&mut self.shown);
            let text = self.own_text(id, repr, host.as_deref_mut());
            self.shown = before;
            new.insert((id, repr), text?);
        }
        self.shown.extend(new);
        Ok(())
    }

    fn who_to_ask(
        &self,
        value: &PyVal,
        repr: bool,
        deep: usize,
        asks: &mut Vec<(ObjId, bool)>,
        steps: &mut u64,
    ) {
        *steps += 1;
        if deep > DEEPEST_TEXT || *steps > 200_000 {
            return;
        }
        let mut each = |v: &PyVal| {
            if matches!(v, PyVal::Handle(_) | PyVal::Tuple(_)) {
                self.who_to_ask(v, true, deep + 1, asks, steps);
            }
        };
        let id = match value {
            PyVal::Tuple(items) => return items.iter().for_each(each),
            PyVal::Handle(id) => *id,
            _ => return,
        };
        let is_object = |key: &&PyKey| matches!(key, PyKey::Object(_) | PyKey::Tuple(_));
        match self.heap.get(id) {
            Some(HeapObj::List(items)) => items.iter().for_each(each),
            Some(HeapObj::Deque { items, .. }) => items.iter().for_each(each),
            Some(HeapObj::Dict(entries)) => {
                for (key, value) in entries {
                    if is_object(&key) {
                        each(&key.to_val());
                    }
                    each(value);
                }
            }
            Some(set @ (HeapObj::Set(_) | HeapObj::FrozenSet(_))) => {
                let items = set.members().unwrap_or(&[]);
                items
                    .iter()
                    .filter(is_object)
                    .for_each(|key| each(&key.to_val()));
            }
            Some(HeapObj::View { dict, .. }) => {
                self.who_to_ask(&PyVal::Handle(*dict), true, deep + 1, asks, steps);
            }
            Some(HeapObj::BoundMethod { receiver, .. }) => each(receiver),
            Some(HeapObj::Slice(parts)) => parts.iter().for_each(each),
            // More than 4,300 digits are an error, which only `own_text` can say.
            Some(HeapObj::BigInt(n)) if n.bits() > 14_281 => asks.push((id, repr)),
            Some(HeapObj::Instance(obj)) => {
                if self
                    .class(obj.class_id)
                    .is_some_and(|c| c.has & Has::TEXT != 0)
                {
                    asks.push((id, repr));
                    return;
                }
                match &obj.inner {
                    Inner::None => {}
                    Inner::Value(inner) => self.who_to_ask(inner, repr, deep + 1, asks, steps),
                    Inner::Exc(exc) => match &exc.args[..] {
                        [one] if !repr && !self.is_key_error(obj.class_id) => {
                            self.who_to_ask(one, false, deep + 1, asks, steps);
                        }
                        all => all.iter().for_each(each),
                    },
                }
            }
            Some(HeapObj::Class(class))
                if class.meta != self.kind_id(Kind::Type)
                    && self
                        .class(class.meta)
                        .is_some_and(|c| c.has & Has::TEXT != 0) =>
            {
                asks.push((id, repr));
            }
            _ => {}
        }
    }

    /// Calls the `__str__` or `__repr__` of an object.
    fn own_text(&mut self, id: ObjId, repr: bool, mut host: Host) -> Res<String> {
        let value = PyVal::Handle(id);
        if let Some(HeapObj::BigInt(n)) = self.heap.get(id) {
            let n = n.clone();
            let digits = self.digits(&n, 10)?;
            return Ok(if n.is_negative() {
                format!("-{digits}")
            } else {
                digits
            });
        }
        let mut names = vec!["__repr__"];
        if !repr {
            names.insert(0, "__str__");
        }
        for name in names {
            // `__str__ = __repr__` of `object` means the other one.
            let args = Vec::new();
            let text = self.call_special(&value, name, args, host.as_deref_mut())?;
            let Some(text) = text else {
                // A class derived from `str` or an exception has a text of its own.
                if name == "__str__" && self.has_own_str(id) {
                    break;
                }
                continue;
            };
            return match self.plain(text) {
                PyVal::Str(text) => Ok(text),
                other => {
                    let of = self.type_name(&other);
                    let why = format!("{name} returned non-string (type {of})");
                    Err(self.type_err(why))
                }
            };
        }
        // Only the other of the two is there: as if there were none.
        let Some(HeapObj::Instance(obj)) = self.heap.get(id) else {
            return Ok(self.val_to_repr(&value));
        };
        match &obj.inner {
            Inner::Value(inner) => {
                let inner = inner.clone();
                self.text_of(&inner, repr, host)
            }
            Inner::Exc(exc) => {
                let (args, class) = (exc.args.clone(), obj.class_id);
                self.exception_text(class, &args, repr, host)
            }
            Inner::None => Ok(self.default_text(id)),
        }
    }

    fn has_own_str(&self, id: ObjId) -> bool {
        let Some(HeapObj::Instance(obj)) = self.heap.get(id) else {
            return false;
        };
        match &obj.inner {
            Inner::Value(PyVal::Str(_)) => true,
            // The text of an exception does not go through its `__repr__`.
            Inner::Exc(_) => true,
            _ => false,
        }
    }

    fn default_text(&self, id: ObjId) -> String {
        let of = match self.heap.get(id) {
            Some(HeapObj::Instance(obj)) => self.class(obj.class_id),
            _ => None,
        };
        let name = of.map_or(String::new(), |c| self.full_name(c));
        format!("<{name} object at {}>", self.address(id))
    }

    /// The text of an object that has none of its own.
    pub(crate) fn object_text(&self, value: &PyVal) -> String {
        match (value, self.heap.of(value)) {
            (PyVal::Handle(id), Some(HeapObj::Instance(_))) => self.default_text(*id),
            (PyVal::Handle(id), _) => {
                format!(
                    "<{} object at {}>",
                    self.type_name(value),
                    self.address(*id)
                )
            }
            _ => format!(
                "<{} object at {}>",
                self.type_name(value),
                self.address(ObjId(1))
            ),
        }
    }

    pub(crate) fn full_name(&self, class: &PyClass) -> String {
        match &*class.module {
            "builtins" => class.qualname.to_string(),
            module => format!("{module}.{}", class.qualname),
        }
    }

    fn address(&self, id: ObjId) -> String {
        format!("0x{:016X}", id.0 * 64 + 0x1_0000)
    }

    /// `around` are the lists and dicts it is in.
    pub(crate) fn write(
        &self,
        value: &PyVal,
        repr: bool,
        around: &mut Vec<ObjId>,
        out: &mut String,
    ) {
        if out.len() > MAX_STR_LEN {
            return;
        }
        if around.len() > DEEPEST_TEXT {
            out.push_str("...");
            return;
        }
        let id = match value {
            PyVal::None => return out.push_str("None"),
            PyVal::Bool(true) => return out.push_str("True"),
            PyVal::Bool(false) => return out.push_str("False"),
            PyVal::Int(n) => return out.push_str(&n.to_string()),
            PyVal::Float(x) => return out.push_str(&float_repr(*x)),
            PyVal::Str(text) if repr => return write_text(text, out),
            PyVal::Str(text) => return out.push_str(text),
            PyVal::Tuple(items) => {
                around.push(UNSEEN);
                out.push('(');
                self.write_row(items.iter(), around, out);
                out.push_str(if items.len() == 1 { ",)" } else { ")" });
                around.pop();
                return;
            }
            PyVal::Handle(id) => *id,
        };
        if let Some(text) = self.shown.get(&(id, repr)) {
            return out.push_str(text);
        }
        let Some(obj) = self.heap.get(id) else {
            return out.push_str("<object>");
        };
        let inside = around.contains(&id);
        match obj {
            HeapObj::List(_) if inside => out.push_str("[...]"),
            HeapObj::Dict(_) if inside => out.push_str("{...}"),
            HeapObj::Deque { .. } if inside => out.push_str("[...]"),
            HeapObj::List(items) => {
                around.push(id);
                out.push('[');
                self.write_row(items.iter(), around, out);
                out.push(']');
                around.pop();
            }
            HeapObj::Deque { items, most, .. } => {
                around.push(id);
                out.push_str("deque([");
                self.write_row(items.iter(), around, out);
                out.push(']');
                if let Some(most) = most {
                    out.push_str(&format!(", maxlen={most}"));
                }
                out.push(')');
                around.pop();
            }
            HeapObj::Dict(entries) => {
                around.push(id);
                out.push('{');
                for (at, (key, value)) in entries.iter().enumerate() {
                    if out.len() > MAX_STR_LEN {
                        break;
                    }
                    if at > 0 {
                        out.push_str(", ");
                    }
                    self.write(&key.to_val(), true, around, out);
                    out.push_str(": ");
                    self.write(value, true, around, out);
                }
                out.push('}');
                around.pop();
            }
            HeapObj::Set(items) if items.is_empty() => out.push_str("set()"),
            HeapObj::FrozenSet(items) if items.is_empty() => out.push_str("frozenset()"),
            HeapObj::Set(_) | HeapObj::FrozenSet(_) => {
                let items = obj.members().unwrap_or(&[]);
                let frozen = matches!(obj, HeapObj::FrozenSet(_));
                out.push_str(if frozen { "frozenset({" } else { "{" });
                around.push(id);
                self.write_keys(items, around, out);
                around.pop();
                out.push_str(if frozen { "})" } else { "}" });
            }
            HeapObj::View { dict, what } => {
                let Some(HeapObj::Dict(entries)) = self.heap.get(*dict) else {
                    return;
                };
                around.push(id);
                out.push_str(match what {
                    View::Keys => "dict_keys([",
                    View::Values => "dict_values([",
                    View::Items => "dict_items([",
                });
                for (at, (key, value)) in entries.iter().enumerate() {
                    if out.len() > MAX_STR_LEN {
                        break;
                    }
                    if at > 0 {
                        out.push_str(", ");
                    }
                    match what {
                        View::Keys => self.write(&key.to_val(), true, around, out),
                        View::Values => self.write(value, true, around, out),
                        View::Items => {
                            out.push('(');
                            self.write(&key.to_val(), true, around, out);
                            out.push_str(", ");
                            self.write(value, true, around, out);
                            out.push(')');
                        }
                    }
                }
                out.push_str("])");
                around.pop();
            }
            HeapObj::Instance(obj) => match &obj.inner {
                Inner::None => out.push_str(&self.default_text(id)),
                Inner::Value(inner) => self.write_inner(obj.class_id, inner, repr, around, out),
                Inner::Exc(exc) => {
                    around.push(id);
                    self.write_exception(obj.class_id, &exc.args, repr, around, out);
                    around.pop();
                }
            },
            HeapObj::Native(NativeObjKind::Player(slot)) => {
                match self.labels.get(&(i64::from(*slot) + 1)) {
                    Some(label) => out.push_str(label),
                    None => out.push_str(&format!("<Player slot={slot}>")),
                }
            }
            HeapObj::Native(NativeObjKind::Entity(number)) => match self.labels.get(number) {
                Some(label) => out.push_str(label),
                None => out.push_str(&format!("<Entity index={}>", number & 0xffff)),
            },
            HeapObj::Native(NativeObjKind::ExceptionObj { message, .. }) => out.push_str(message),
            HeapObj::Native(NativeObjKind::Module { name, .. }) => {
                out.push_str(&format!("<module '{name}'>"));
            }
            HeapObj::Native(NativeObjKind::Pattern(pattern)) => out.push_str(&pattern.shown()),
            HeapObj::Native(NativeObjKind::Match(found)) => out.push_str(&found.shown()),
            HeapObj::Lib(at) => {
                out.push_str(&format!("<module '{}'>", self.libs[*at as usize].name));
            }
            HeapObj::Native(_) => out.push_str(&format!("<{}>", self.type_name(value))),
            HeapObj::BigInt(n) => out.push_str(&n.to_string()),
            HeapObj::Bytes(bytes) => write_bytes(bytes, out),
            HeapObj::Range { start, stop, step } => out.push_str(&match step {
                1 => format!("range({start}, {stop})"),
                _ => format!("range({start}, {stop}, {step})"),
            }),
            HeapObj::Slice(parts) => {
                around.push(id);
                out.push_str("slice(");
                self.write_row(parts.iter(), around, out);
                out.push(')');
                around.pop();
            }
            HeapObj::Class(class) => {
                out.push_str(&format!("<class '{}'>", self.full_name(class)));
            }
            HeapObj::Function(f) => {
                let name = &*f.code.qualname;
                out.push_str(&format!("<function {name} at {}>", self.address(id)));
            }
            HeapObj::BoundMethod { receiver, func } => {
                let name = match self.heap.of(func) {
                    Some(HeapObj::Function(f)) => f.code.qualname.to_string(),
                    _ => self.type_name(func),
                };
                out.push_str(&format!("<bound method {name} of "));
                around.push(id);
                self.write(receiver, true, around, out);
                around.pop();
                out.push('>');
            }
            HeapObj::Builtin(native) if native.method => {
                out.push_str(&format!(
                    "<method '{}' of '{}' objects>",
                    native.name,
                    native.kind.name()
                ));
            }
            HeapObj::Builtin(native) => {
                out.push_str(&format!("<built-in function {}>", native.short()));
            }
            HeapObj::BoundBuiltin { receiver, native } => {
                let of = self.type_name(receiver);
                let at = self.address(id);
                let name = native.short();
                out.push_str(&format!("<built-in method {name} of {of} object at {at}>"));
            }
            HeapObj::NativeFn(name) => {
                let name = name.rsplit('.').next().unwrap_or(name);
                match name.starts_with(char::is_uppercase) {
                    true => out.push_str(&format!("<class 'cs16.{name}'>")),
                    false => out.push_str(&format!("<built-in function {name}>")),
                }
            }
            HeapObj::BoundNativeMethod { method, .. } => {
                out.push_str(&format!("<built-in method {method}>"));
            }
            HeapObj::Generator(generator) => {
                let at = self.address(id);
                out.push_str(&format!("<generator object {} at {at}>", generator.name));
            }
            HeapObj::Ellipsis => out.push_str("Ellipsis"),
            HeapObj::NotImplemented => out.push_str("NotImplemented"),
            HeapObj::Alias(alias) => out.push_str(&alias.text),
            HeapObj::Super { class, kind, .. } => {
                let (class, kind) = (self.class_name(*class), self.class_name(*kind));
                out.push_str(&format!("<super: <class '{class}'>, <{kind} object>>"));
            }
            HeapObj::Iter(_)
            | HeapObj::Property(_)
            | HeapObj::StaticMethod(_)
            | HeapObj::ClassMethod(_)
            | HeapObj::Cell(_)
            | HeapObj::Names(_) => {
                let of = self.type_name(value);
                out.push_str(&format!("<{of} object at {}>", self.address(id)));
            }
        }
    }

    fn write_inner(
        &self,
        class: ObjId,
        inner: &PyVal,
        repr: bool,
        around: &mut Vec<ObjId>,
        out: &mut String,
    ) {
        let named = matches!(
            self.kind_of(inner),
            Kind::Set | Kind::FrozenSet | Kind::Deque
        );
        if !named {
            return self.write(inner, repr, around, out);
        }
        // `Tags({1, 2})`.
        let mut text = String::new();
        self.write(inner, true, around, &mut text);
        let name = self.class_name(class);
        let body = match self.kind_of(inner) {
            Kind::Set if text == "set()" => "()".to_string(),
            Kind::Set => format!("({text})"),
            _ => text[text.find('(').unwrap_or(0)..].to_string(),
        };
        out.push_str(&name);
        out.push_str(&body);
    }

    fn write_row<'a>(
        &self,
        items: impl Iterator<Item = &'a PyVal>,
        around: &mut Vec<ObjId>,
        out: &mut String,
    ) {
        for (at, item) in items.enumerate() {
            if out.len() > MAX_STR_LEN {
                return;
            }
            if at > 0 {
                out.push_str(", ");
            }
            self.write(item, true, around, out);
        }
    }

    fn write_keys(&self, keys: &[PyKey], around: &mut Vec<ObjId>, out: &mut String) {
        for (at, key) in keys.iter().enumerate() {
            if out.len() > MAX_STR_LEN {
                return;
            }
            if at > 0 {
                out.push_str(", ");
            }
            self.write(&key.to_val(), true, around, out);
        }
    }

    /// `int | None`.
    pub(crate) fn union(&mut self, a: &PyVal, b: &PyVal) -> Res<Option<PyVal>> {
        let mut args: Vec<PyVal> = Vec::new();
        let same = |a: &PyVal, b: &PyVal| match (a, b) {
            (PyVal::Handle(a), PyVal::Handle(b)) => a == b,
            (PyVal::None, PyVal::None) => true,
            _ => false,
        };
        let many = |side: &PyVal| match self.heap.of(side) {
            Some(HeapObj::Alias(alias)) => alias.args.len() as u64,
            _ => 1,
        };
        let all = many(a) + many(b);
        self.consume_fuel(all / 8 + all * all / 2048)?;
        for side in [a, b] {
            let parts = match self.heap.of(side) {
                Some(HeapObj::Alias(alias)) if alias.union => alias.args.clone(),
                Some(HeapObj::Class(_) | HeapObj::Alias(_) | HeapObj::NativeFn(_)) => {
                    vec![side.clone()]
                }
                None if side.is_none() => vec![PyVal::None],
                _ => return Ok(None),
            };
            for part in parts {
                if !args.iter().any(|a| same(a, &part)) {
                    args.push(part);
                }
            }
        }
        if let [one] = &args[..] {
            return Ok(Some(one.clone()));
        }
        let names: Vec<String> = args.iter().map(|a| self.type_text(a)).collect();
        let made = PyAlias {
            text: names.join(" | "),
            origin: PyVal::None,
            args,
            union: true,
        };
        self.new_obj(HeapObj::Alias(Box::new(made))).map(Some)
    }

    /// A type as it stands in the text of `list[int]`.
    pub(crate) fn type_text(&self, value: &PyVal) -> String {
        match self.heap.of(value) {
            Some(HeapObj::Class(class)) => self.full_name(class),
            Some(HeapObj::Ellipsis) => "...".to_string(),
            Some(HeapObj::NativeFn(name)) => name.rsplit('.').next().unwrap_or(name).to_string(),
            Some(HeapObj::List(items)) => {
                let items: Vec<String> = items.iter().map(|i| self.type_text(i)).collect();
                format!("[{}]", items.join(", "))
            }
            _ => self.val_to_repr(value),
        }
    }

    /// `|` between two classes.
    pub(crate) fn type_op(&mut self, op: BinOp, a: &PyVal, b: &PyVal) -> Res<Option<PyVal>> {
        match op {
            BinOp::BitOr => {
                let one = |v: &PyVal| {
                    matches!(
                        self.heap.of(v),
                        Some(HeapObj::Class(_) | HeapObj::Alias(_) | HeapObj::NativeFn(_))
                    )
                };
                match one(a) || one(b) {
                    true => self.union(a, b),
                    false => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }
}

/// Stands for a tuple, which has no place in memory, in the list of what is around a value.
const UNSEEN: ObjId = ObjId(usize::MAX - 1);

/// A text as Python writes it in a program.
pub(crate) fn write_text(text: &str, out: &mut String) {
    let quote = match text.contains('\'') && !text.contains('"') {
        true => '"',
        false => '\'',
    };
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if crate::text::is_printable(c) => out.push(c),
            c => {
                let n = c as u32;
                out.push_str(&match n {
                    0..=0xff => format!("\\x{n:02x}"),
                    0x100..=0xffff => format!("\\u{n:04x}"),
                    _ => format!("\\U{n:08x}"),
                });
            }
        }
    }
    out.push(quote);
}

fn write_bytes(bytes: &[u8], out: &mut String) {
    let quote = match bytes.contains(&b'\'') && !bytes.contains(&b'"') {
        true => b'"',
        false => b'\'',
    };
    out.push('b');
    out.push(char::from(quote));
    for b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b if *b == quote => {
                out.push('\\');
                out.push(char::from(*b));
            }
            b' '..=b'~' => out.push(char::from(*b)),
            b => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(char::from(quote));
}
