//! Runtime value representation and mark-and-sweep GC heap (`Send`, zero `unsafe`).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use cs_mod_api::{CustomWeaponSpec, HookId, HookPhase, MenuItemSpec};

use cs_mod_host::live::LiveValue;

use crate::bigint::BigInt;
use crate::builtins::Native;
use crate::code::{Code, Params};
use crate::live::Method;
use crate::run::Frame;
use crate::shared::{Keys, Tuple};

/// Handle into the VM's owned object arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjId(pub usize);

/// The name of a variable or attribute.
pub type Name = Arc<str>;

/// Runtime Python value.
#[derive(Debug, Clone)]
pub enum PyVal {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Tuple(Tuple),
    Handle(ObjId),
}

/// Stands where a variable has no value.
pub const UNBOUND: PyVal = PyVal::Handle(ObjId(usize::MAX));

impl PyVal {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(n) => Some(*n as f64),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn is_unbound(&self) -> bool {
        matches!(self, Self::Handle(ObjId(usize::MAX)))
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::Str(text.into())
    }

    pub fn tuple(items: impl Into<Vec<Self>>) -> Self {
        Self::Tuple(Tuple::new(items.into()))
    }

    #[inline]
    pub fn approx_size(&self) -> usize {
        match self {
            Self::Str(s) => 24 + s.len(),
            Self::Tuple(items) => items.bytes(),
            _ => 24,
        }
    }
}

/// Hashable key for Python `dict` and `set`.
#[derive(Debug, Clone)]
pub enum PyKey {
    None,
    Bool(bool),
    Int(i64),
    /// A float that is a whole number: the same key as the `Int`.
    Whole(i64),
    FloatBits(u64),
    Str(String),
    Tuple(Keys),
    Object(ObjKey),
}

/// An object as a key. Two objects of the same player or entity are one key.
#[derive(Debug, Clone)]
pub struct ObjKey {
    pub same: Same,
    /// The object itself, for who reads the key.
    pub id: ObjId,
}

/// What makes two objects one key.
#[derive(Debug, Clone)]
pub enum Same {
    Player(u8),
    Entity(i64),
    Object(ObjId),
    Big(Arc<BigInt>),
    Bytes(Arc<[u8]>),
    /// The members of a frozenset.
    Frozen(Keys),
    /// An object with a plain value in it, as a member of an `IntEnum`.
    Value(Box<PyKey>),
    /// An object with a `__hash__` of its own: its `__eq__` says whether it is the same.
    Hashed(i64),
}

impl PyKey {
    /// The key without the object around it.
    pub(crate) fn core(&self) -> &Self {
        match self {
            Self::Object(ObjKey {
                same: Same::Value(inner),
                ..
            }) => inner.core(),
            _ => self,
        }
    }

    /// Whether they are one key; `None` if only an `__eq__` can say so.
    pub fn same_as(&self, other: &Self) -> Option<bool> {
        let (a, b) = (self.core(), other.core());
        let whole = |key: &Self| match key {
            Self::Bool(b) => Some(i64::from(*b)),
            Self::Int(n) | Self::Whole(n) => Some(*n),
            _ => None,
        };
        Some(match (a, b) {
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::None, Self::None) => true,
            (Self::FloatBits(a), Self::FloatBits(b)) => a == b,
            (Self::Tuple(a), Self::Tuple(b)) => {
                if a.is(b) {
                    return Some(true);
                }
                if a.len() != b.len() || !a.asks() && !b.asks() && a.hash() != b.hash() {
                    return Some(false);
                }
                let mut sure = true;
                for (a, b) in a.iter().zip(b) {
                    match a.same_as(b) {
                        Some(false) => return Some(false),
                        Some(true) => {}
                        None => sure = false,
                    }
                }
                return sure.then_some(true);
            }
            (Self::Object(a), Self::Object(b)) => match (&a.same, &b.same) {
                _ if a.id == b.id => true,
                (Same::Player(a), Same::Player(b)) => a == b,
                (Same::Entity(a), Same::Entity(b)) => a == b,
                (Same::Object(a), Same::Object(b)) => a == b,
                (Same::Big(a), Same::Big(b)) => a == b,
                (Same::Bytes(a), Same::Bytes(b)) => a == b,
                (Same::Frozen(a), Same::Frozen(b)) => a.same_members(b),
                (Same::Hashed(a), Same::Hashed(b)) if a == b => return None,
                (Same::Hashed(n), _) if *n == crate::builtins::hash_of(other) => return None,
                (_, Same::Hashed(n)) if *n == crate::builtins::hash_of(self) => return None,
                _ => false,
            },
            (
                Self::Object(ObjKey {
                    same: Same::Hashed(n),
                    ..
                }),
                _,
            ) if *n == crate::builtins::hash_of(other) => {
                return None;
            }
            (
                _,
                Self::Object(ObjKey {
                    same: Same::Hashed(n),
                    ..
                }),
            ) if *n == crate::builtins::hash_of(self) => {
                return None;
            }
            _ => match (whole(a), whole(b)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        })
    }

    /// The place of this key among others; `None` if an `__eq__` has to say it.
    pub fn place_in<'a>(&self, mut keys: impl Iterator<Item = &'a Self>) -> Option<Option<usize>> {
        let mut asks = self.asks();
        if asks {
            return None;
        }
        let place = match self {
            // Most keys are texts.
            Self::Str(text) => keys.position(|k| match k {
                Self::Str(other) => other == text,
                Self::Object(_) => {
                    asks |= k.asks();
                    k == self
                }
                _ => false,
            }),
            // Numbers of the plugin's own come next.
            Self::Int(n) => keys.position(|k| match k {
                Self::Int(other) => other == n,
                Self::Str(_) => false,
                _ => {
                    asks |= k.asks();
                    k == self
                }
            }),
            _ => keys.position(|k| {
                asks |= k.asks();
                k == self
            }),
        };
        if place.is_none() && asks {
            None
        } else {
            Some(place)
        }
    }

    /// How many keys are inside each other in it.
    pub fn levels(&self) -> usize {
        match self {
            Self::Tuple(keys) => keys.levels(),
            Self::Object(key) => match &key.same {
                Same::Frozen(keys) => keys.levels(),
                Same::Value(inner) => 1 + inner.levels(),
                _ => 1,
            },
            _ => 1,
        }
    }

    /// Whether a comparison of it can need an `__eq__`.
    pub fn asks(&self) -> bool {
        match self {
            Self::Tuple(items) => items.asks(),
            Self::Object(key) => matches!(key.same, Same::Hashed(_)),
            _ => false,
        }
    }

    pub fn approx_size(&self) -> usize {
        match self {
            Self::Str(s) => 24 + s.len(),
            Self::Tuple(items) => items.bytes(),
            Self::Object(key) => match &key.same {
                Same::Frozen(items) => items.bytes(),
                Same::Value(inner) => 24 + inner.approx_size(),
                Same::Big(n) => 24 + n.parts() * 4,
                Same::Bytes(bytes) => 24 + bytes.len(),
                _ => 24,
            },
            _ => 24,
        }
    }

    pub fn to_val(&self) -> PyVal {
        match self {
            Self::None => PyVal::None,
            Self::Bool(b) => PyVal::Bool(*b),
            Self::Int(n) => PyVal::Int(*n),
            Self::Whole(n) => PyVal::Float(*n as f64),
            Self::FloatBits(b) => PyVal::Float(f64::from_bits(*b)),
            Self::Str(s) => PyVal::Str(s.clone()),
            Self::Tuple(items) => PyVal::tuple(items.iter().map(Self::to_val).collect::<Vec<_>>()),
            Self::Object(key) => PyVal::Handle(key.id),
        }
    }
}

impl PartialEq for PyKey {
    fn eq(&self, other: &Self) -> bool {
        self.same_as(other) == Some(true)
    }
}

impl Eq for PyKey {}

/// Metadata extracted from `@mod.info(...)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PyPluginMeta {
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// `None` when the plugin does not say; an empty list asks for none.
    pub permissions: Option<Vec<String>>,
    pub fuel_per_frame: Option<u64>,
}

/// The attributes of an object or a class, in the order in which they came.
#[derive(Debug, Clone, Default)]
pub struct Attrs(Vec<(Name, PyVal)>);

impl Attrs {
    pub fn get(&self, name: &str) -> Option<&PyVal> {
        self.0.iter().find(|(n, _)| **n == *name).map(|(_, v)| v)
    }

    /// The place of `name`, which is found at once if it is the same text in memory.
    pub fn place(&self, name: &Name) -> Option<usize> {
        let same = |n: &Name| Arc::ptr_eq(n, name) || **n == **name;
        self.0.iter().position(|(n, _)| same(n))
    }

    pub fn at(&self, place: usize) -> &PyVal {
        &self.0[place].1
    }

    /// Gives the value that was there.
    pub fn set(&mut self, name: &Name, value: PyVal) -> Option<PyVal> {
        match self.place(name) {
            Some(at) => Some(std::mem::replace(&mut self.0[at].1, value)),
            None => {
                self.0.push((name.clone(), value));
                None
            }
        }
    }

    /// Gives the old value, or `value` back if there is no such attribute.
    pub fn replace(&mut self, name: &str, value: PyVal) -> Result<PyVal, PyVal> {
        match self.0.iter_mut().find(|(n, _)| **n == *name) {
            Some((_, place)) => Ok(std::mem::replace(place, value)),
            None => Err(value),
        }
    }

    pub fn put(&mut self, name: &str, value: PyVal) {
        self.set(&Name::from(name), value);
    }

    pub fn remove(&mut self, name: &str) -> Option<PyVal> {
        let at = self.0.iter().position(|(n, _)| **n == *name)?;
        Some(self.0.remove(at).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Name, PyVal)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn bytes(&self) -> usize {
        let one = |(n, v): &(Name, PyVal)| 24 + n.len() + v.approx_size();
        self.0.iter().map(one).sum()
    }
}

/// User-defined Python function or lambda.
#[derive(Debug, Clone)]
pub struct PyFunc {
    pub name: String,
    /// The file it was written in, for tracebacks.
    pub file: Arc<str>,
    pub params: Arc<Params>,
    pub line: usize,
    pub code: Arc<Code>,
    /// Those of the last parameters.
    pub defaults: Vec<PyVal>,
    /// Those of the parameters that are given by name; unbound for one without.
    pub named_defaults: Vec<PyVal>,
    /// The variables of the functions around it.
    pub cells: Vec<ObjId>,
    /// Whose global variables it uses: 0 is the plugin, the others are the modules of Python.
    pub space: u32,
    pub attrs: Attrs,
}

impl PyFunc {
    /// `Class.method` or `outer.<locals>.inner`, as errors say it.
    pub fn qualname(&self) -> &str {
        match self.attrs.get("__qualname__") {
            Some(PyVal::Str(text)) => text,
            _ => &self.code.qualname,
        }
    }
}

/// The types that the interpreter itself knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Object,
    Type,
    None,
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    Tuple,
    List,
    Dict,
    Set,
    FrozenSet,
    Range,
    Slice,
    Function,
    Method,
    Builtin,
    BuiltinMethod,
    Module,
    Generator,
    Property,
    StaticMethod,
    ClassMethod,
    Super,
    Exception,
    Ellipsis,
    NotImplemented,
    Deque,
    Keys,
    Values,
    Items,
    Zip,
    Map,
    Filter,
    Enumerate,
    Reversed,
    Iterator,
    Alias,
    Union,
    Cell,
    /// An object of the game.
    Game,
}

impl Kind {
    pub const ALL: [(Self, &'static str); 42] = [
        (Self::Object, "object"),
        (Self::Type, "type"),
        (Self::None, "NoneType"),
        (Self::Bool, "bool"),
        (Self::Int, "int"),
        (Self::Float, "float"),
        (Self::Str, "str"),
        (Self::Bytes, "bytes"),
        (Self::Tuple, "tuple"),
        (Self::List, "list"),
        (Self::Dict, "dict"),
        (Self::Set, "set"),
        (Self::FrozenSet, "frozenset"),
        (Self::Range, "range"),
        (Self::Slice, "slice"),
        (Self::Function, "function"),
        (Self::Method, "method"),
        (Self::Builtin, "builtin_function_or_method"),
        (Self::BuiltinMethod, "method_descriptor"),
        (Self::Module, "module"),
        (Self::Generator, "generator"),
        (Self::Property, "property"),
        (Self::StaticMethod, "staticmethod"),
        (Self::ClassMethod, "classmethod"),
        (Self::Super, "super"),
        (Self::Exception, "BaseException"),
        (Self::Ellipsis, "ellipsis"),
        (Self::NotImplemented, "NotImplementedType"),
        (Self::Deque, "deque"),
        (Self::Keys, "dict_keys"),
        (Self::Values, "dict_values"),
        (Self::Items, "dict_items"),
        (Self::Zip, "zip"),
        (Self::Map, "map"),
        (Self::Filter, "filter"),
        (Self::Enumerate, "enumerate"),
        (Self::Reversed, "reversed"),
        (Self::Iterator, "iterator"),
        (Self::Alias, "GenericAlias"),
        (Self::Union, "Union"),
        (Self::Cell, "cell"),
        (Self::Game, "game object"),
    ];
}

/// A class: one of the plugin, of a module of Python, or a type of the interpreter.
#[derive(Debug, Clone)]
pub struct PyClass {
    pub name: Name,
    pub qualname: Name,
    /// The module it was made in.
    pub module: Name,
    pub bases: Vec<ObjId>,
    /// Itself, then where its attributes are looked for, in this order.
    pub mro: Vec<ObjId>,
    pub meta: ObjId,
    pub attrs: Attrs,
    /// What its objects are made of.
    pub base: Kind,
    /// It is the type of the interpreter itself, not one derived from it.
    pub native: bool,
    /// See [`Has`].
    pub has: u16,
}

/// What a class has or gets from its bases, to know it without a search.
pub struct Has;

impl Has {
    pub const GETATTR: u16 = 1;
    pub const SETATTR: u16 = 2;
    pub const DELATTR: u16 = 4;
    /// A property, or another object with `__set__`.
    pub const DATA: u16 = 8;
    pub const EQ: u16 = 16;
    pub const HASH: u16 = 32;
    /// `__hash__ = None`, or an `__eq__` without a `__hash__`.
    pub const NO_HASH: u16 = 64;
    /// `__str__`, `__repr__` or `__format__`.
    pub const TEXT: u16 = 128;
    /// `__getitem__`, `__iter__`, `__len__`, `__contains__`...: a class derived from a list or
    /// dict that changes what these do.
    pub const ITEMS: u16 = 256;
    /// Abstract methods without a body.
    pub const ABSTRACT: u16 = 512;
    pub const SLOTS: u16 = 1024;
    pub const NEW: u16 = 2048;
}

/// What an object has in itself besides its attributes.
#[derive(Debug, Clone)]
pub enum Inner {
    None,
    /// The value of a class derived from `int`, `str`, `list`, `dict`...
    Value(PyVal),
    Exc(Box<ExcData>),
}

/// What an exception knows.
#[derive(Debug, Clone)]
pub struct ExcData {
    pub args: Vec<PyVal>,
    pub cause: PyVal,
    pub context: PyVal,
    pub suppress: bool,
    /// Where it was raised.
    pub frames: Vec<crate::error::CallFrame>,
}

/// Instance of a class.
#[derive(Debug, Clone)]
pub struct PyInstance {
    pub class_id: ObjId,
    pub attrs: Attrs,
    /// The attributes, once somebody asked for the `__dict__`.
    pub dict: Option<ObjId>,
    pub inner: Inner,
}

/// Mutable hook event object exposed to `@mod.hook(...)` callbacks.
#[derive(Debug, Clone)]
pub struct PyEventObj {
    pub hook: HookId,
    pub phase: HookPhase,
    pub fields: BTreeMap<String, PyVal>,
    pub single_player_slot: Option<u8>,
    /// What a hook wrote into the fields that can be changed, see [`crate::events`]. An event has
    /// at most one of each kind.
    pub new_int: Option<i32>,
    pub new_float: Option<f32>,
    pub new_text: Option<String>,
}

/// Paginated GoldSrc menu builder exposed as `cs16.Menu`.
#[derive(Debug, Clone)]
pub struct PyMenuObj {
    pub title: String,
    pub items: Vec<MenuItemSpec>,
    pub callback: Option<PyVal>,
    pub per_page: u8,
    pub allow_exit: bool,
    pub back_label: Option<String>,
    pub next_label: Option<String>,
    pub exit_label: Option<String>,
    pub number_color: String,
    pub created_id: Option<u32>,
    /// All that it made on the server and that are still there, by the last `show`.
    pub shown: Vec<u32>,
}

/// Decorator objects produced by `@mod.info(...)`, `@mod.hook(...)`, etc.
#[derive(Debug, Clone)]
pub enum PyDecoratorKind {
    Info(PyPluginMeta),
    Hook {
        hook: HookId,
        phase: HookPhase,
        priority: i32,
        /// The messages it is for; none is all of them.
        only: Vec<String>,
    },
    ChatCommand {
        commands: Vec<String>,
        suppress: bool,
        description: String,
        flags: u32,
    },
    ConsoleCommand {
        commands: Vec<String>,
        description: String,
        flags: u32,
    },
    Timer {
        interval_sec: f64,
        repeat: bool,
        arg: i32,
    },
    ExportFn {
        name: String,
    },
    OnEvent {
        event_name: String,
    },
    /// A live call that waits for its function, which goes to `func_at`.
    Live {
        method: &'static Method,
        args: Vec<LiveValue>,
        func_at: usize,
    },
}

/// Native host / stdlib objects backed by Rust.
#[derive(Debug, Clone)]
pub enum NativeObjKind {
    Mod,
    Vfx,
    Storage,
    Leaderboard,
    Player(u8),
    /// Its handle, see `cs_mod_host::natives::entity_handle`, or only its index.
    Entity(i64),
    Event(PyEventObj),
    Menu(Box<PyMenuObj>),
    CustomWeapon(Box<CustomWeaponSpec>),
    /// A cvar by its name; `fallback` is its value while the plugin is loaded.
    Cvar {
        name: String,
        fallback: String,
    },
    /// `re.compile`.
    Pattern(crate::regexp::PyPattern),
    Match(crate::regexp::PyMatch),
    /// `mod.round`.
    Round,
    /// One weapon a player carries.
    Weapon {
        slot: u8,
        id: u8,
    },
    Module {
        name: String,
        attrs: BTreeMap<String, PyVal>,
    },
    Decorator(Box<PyDecoratorKind>),
    /// An object of a class in `live`; `key` is what its live calls start with.
    Made {
        class: &'static str,
        key: LiveValue,
    },
    ExceptionType(String),
    ExceptionObj {
        kind: String,
        message: String,
    },
}

/// Which part of a dict a view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Keys,
    Values,
    Items,
}

/// What gives one value after the other.
#[derive(Debug, Clone)]
pub enum PyIter {
    Range {
        next: i64,
        step: i64,
        left: u64,
    },
    /// A list or tuple.
    Seq {
        of: PyVal,
        at: usize,
    },
    Text {
        text: String,
        at: usize,
    },
    Bytes {
        bytes: Arc<[u8]>,
        at: usize,
    },
    /// `len` is the length at the start: a dict must not grow in a loop over it.
    Dict {
        dict: ObjId,
        what: View,
        at: usize,
        len: usize,
    },
    Set {
        set: ObjId,
        at: usize,
        len: usize,
    },
    Deque {
        of: ObjId,
        at: usize,
        left: usize,
        changes: u32,
    },
    /// Backwards; `left` items are still to come.
    Reversed {
        of: PyVal,
        left: usize,
    },
    /// Backwards over a dict.
    ReversedDict {
        dict: ObjId,
        what: View,
        left: usize,
    },
    Enumerate {
        inner: PyVal,
        next: PyVal,
    },
    Zip {
        inners: Vec<PyVal>,
        strict: bool,
    },
    Map {
        func: PyVal,
        inners: Vec<PyVal>,
    },
    Filter {
        func: PyVal,
        inner: PyVal,
    },
    /// `iter(func, until)`.
    Call {
        func: PyVal,
        until: PyVal,
    },
    /// An object that has only `__getitem__`.
    Index {
        of: PyVal,
        at: i64,
    },
    Done,
}

/// An iterator, and how many others are inside each other in it.
#[derive(Debug, Clone)]
pub struct IterObj {
    pub iter: PyIter,
    pub depth: u8,
}

/// A generator: its frame and values while it does not run.
#[derive(Debug, Clone)]
pub struct PyGen {
    pub name: Name,
    pub state: GenState,
    /// The exception that is being handled in it.
    pub handled: Option<PyVal>,
}

#[derive(Debug, Clone)]
pub enum GenState {
    /// It has not run yet, or stands at a `yield`.
    Waiting {
        frame: Box<Frame>,
        values: Vec<PyVal>,
        started: bool,
    },
    Running,
    Done,
}

/// `list[int]`, `int | None` and the names of `typing`.
#[derive(Debug, Clone)]
pub struct PyAlias {
    pub text: String,
    pub origin: PyVal,
    pub args: Vec<PyVal>,
    pub union: bool,
}

/// Heap-allocated Python object stored in [`Heap`].
#[derive(Debug, Clone)]
pub enum HeapObj {
    List(Vec<PyVal>),
    Dict(Vec<(PyKey, PyVal)>),
    Set(Vec<PyKey>),
    Function(Box<PyFunc>),
    BoundMethod {
        receiver: PyVal,
        func: PyVal,
    },
    NativeFn(String),
    BoundNativeMethod {
        receiver: PyVal,
        method: String,
    },
    Class(Box<PyClass>),
    Instance(PyInstance),
    Native(NativeObjKind),
    /// A function or method of Python itself.
    Builtin(&'static Native),
    BoundBuiltin {
        receiver: PyVal,
        native: &'static Native,
    },
    BigInt(BigInt),
    Bytes(Arc<[u8]>),
    FrozenSet(Keys),
    Range {
        start: i64,
        stop: i64,
        step: i64,
    },
    Slice(Box<[PyVal; 3]>),
    Iter(IterObj),
    Generator(PyGen),
    View {
        dict: ObjId,
        what: View,
    },
    Deque {
        items: VecDeque<PyVal>,
        most: Option<usize>,
        /// Counts up with every change, which must not happen in a loop over it.
        changes: u32,
    },
    Property(Box<[PyVal; 4]>),
    StaticMethod(PyVal),
    ClassMethod(PyVal),
    /// The attributes behind `class` in the order of the classes of `kind`.
    Super {
        class: ObjId,
        receiver: PyVal,
        kind: ObjId,
    },
    Alias(Box<PyAlias>),
    /// A variable that several functions share.
    Cell(PyVal),
    /// A module of Python, by its number in `PyVm::libs`.
    Lib(u32),
    /// The variables in the body of a class while it runs.
    Names(Attrs),
    Ellipsis,
    NotImplemented,
}

fn vals_size(items: &[PyVal]) -> usize {
    items
        .iter()
        .fold(0usize, |n, v| n.saturating_add(v.approx_size()))
}

/// The bytes of a name that is no usual one.
fn long_name(name: &str) -> usize {
    match name.len() {
        0..=128 => 0,
        len => len,
    }
}

impl HeapObj {
    /// The members of a set or frozenset.
    #[inline]
    pub fn members(&self) -> Option<&[PyKey]> {
        match self {
            Self::Set(keys) => Some(keys),
            Self::FrozenSet(keys) => Some(keys),
            _ => None,
        }
    }

    pub fn approx_size(&self) -> usize {
        match self {
            Self::List(items) => 48usize.saturating_add(vals_size(items)),
            Self::Deque { items, .. } => {
                let (a, b) = items.as_slices();
                64usize
                    .saturating_add(vals_size(a))
                    .saturating_add(vals_size(b))
            }
            Self::Dict(entries) => {
                64 + entries.iter().fold(0usize, |n, (k, v)| {
                    n.saturating_add(k.approx_size())
                        .saturating_add(v.approx_size())
                })
            }
            Self::Set(items) => {
                48 + items
                    .iter()
                    .fold(0usize, |n, k| n.saturating_add(k.approx_size()))
            }
            Self::FrozenSet(items) => 24 + items.bytes(),
            Self::Function(f) => {
                let inside = vals_size(&f.defaults) + vals_size(&f.named_defaults);
                128 + inside + f.cells.len() * 8 + f.attrs.bytes() + long_name(&f.name)
            }
            Self::BoundMethod { receiver, func } => 48usize
                .saturating_add(receiver.approx_size())
                .saturating_add(func.approx_size()),
            Self::NativeFn(s) => 32usize.saturating_add(s.len()),
            Self::BoundNativeMethod { receiver, method } => 48usize
                .saturating_add(receiver.approx_size())
                .saturating_add(method.len()),
            Self::BoundBuiltin { receiver, .. } => 48usize.saturating_add(receiver.approx_size()),
            Self::Class(c) => {
                let names = long_name(&c.name) + long_name(&c.qualname) + long_name(&c.module);
                96 + (c.bases.len() + c.mro.len()) * 8 + c.attrs.bytes() + names
            }
            Self::Instance(i) => {
                let inner = match &i.inner {
                    Inner::None => 0,
                    Inner::Value(value) => value.approx_size(),
                    Inner::Exc(exc) => 96 + vals_size(&exc.args) + exc.frames.len() * 32,
                };
                64usize
                    .saturating_add(i.attrs.bytes())
                    .saturating_add(inner)
            }
            Self::Native(NativeObjKind::Module { attrs, .. }) => {
                64 + attrs
                    .iter()
                    .fold(0usize, |n, (k, v)| n + 24 + k.len() + v.approx_size())
            }
            Self::Native(NativeObjKind::Event(ev)) => {
                128 + ev
                    .fields
                    .iter()
                    .fold(0usize, |n, (k, v)| n + 24 + k.len() + v.approx_size())
            }
            Self::Native(NativeObjKind::ExceptionObj { kind, message }) => 64usize
                .saturating_add(kind.len())
                .saturating_add(message.len()),
            Self::Native(NativeObjKind::Pattern(pattern)) => pattern.bytes(),
            Self::Native(NativeObjKind::Match(found)) => found.bytes(),
            Self::Native(_) => 128,
            Self::BigInt(n) => 32 + n.parts() * 4,
            Self::Bytes(bytes) => 40 + bytes.len(),
            Self::Slice(parts) => 24 + vals_size(&parts[..]),
            Self::Property(parts) => 24 + vals_size(&parts[..]),
            Self::Iter(it) => 48 + it.iter.bytes(),
            Self::Generator(g) => match &g.state {
                GenState::Waiting { values, .. } => 160usize.saturating_add(vals_size(values)),
                _ => 64,
            },
            Self::StaticMethod(v) | Self::ClassMethod(v) | Self::Cell(v) => 24 + v.approx_size(),
            Self::Super { receiver, .. } => 48 + receiver.approx_size(),
            Self::Alias(alias) => 64 + alias.text.len() + vals_size(&alias.args),
            Self::Names(attrs) => 48 + attrs.bytes(),
            Self::Builtin(_)
            | Self::Range { .. }
            | Self::View { .. }
            | Self::Lib(_)
            | Self::Ellipsis
            | Self::NotImplemented => 48,
        }
    }

    fn trace_children(&self, stack: &mut Vec<ObjId>) {
        let all = |items: &[PyVal], stack: &mut Vec<ObjId>| {
            for v in items {
                collect_val_handles(v, stack);
            }
        };
        match self {
            Self::List(items) => all(items, stack),
            Self::Deque { items, .. } => {
                let (a, b) = items.as_slices();
                all(a, stack);
                all(b, stack);
            }
            Self::Dict(entries) => {
                for (k, v) in entries {
                    collect_key_handles(k, stack);
                    collect_val_handles(v, stack);
                }
            }
            Self::Set(keys) => {
                for k in keys {
                    collect_key_handles(k, stack);
                }
            }
            Self::FrozenSet(keys) => {
                for k in keys {
                    collect_key_handles(k, stack);
                }
            }
            Self::Function(f) => {
                stack.extend(&f.cells);
                all(&f.defaults, stack);
                all(&f.named_defaults, stack);
                f.attrs
                    .iter()
                    .for_each(|(_, v)| collect_val_handles(v, stack));
            }
            Self::BoundMethod { receiver, func } => {
                collect_val_handles(receiver, stack);
                collect_val_handles(func, stack);
            }
            Self::BoundNativeMethod { receiver, .. } | Self::BoundBuiltin { receiver, .. } => {
                collect_val_handles(receiver, stack);
            }
            Self::Class(c) => {
                stack.extend(c.bases.iter().chain(&c.mro));
                stack.push(c.meta);
                c.attrs
                    .iter()
                    .for_each(|(_, v)| collect_val_handles(v, stack));
            }
            Self::Instance(i) => {
                stack.push(i.class_id);
                stack.extend(i.dict);
                i.attrs
                    .iter()
                    .for_each(|(_, v)| collect_val_handles(v, stack));
                match &i.inner {
                    Inner::None => {}
                    Inner::Value(v) => collect_val_handles(v, stack),
                    Inner::Exc(exc) => {
                        all(&exc.args, stack);
                        collect_val_handles(&exc.cause, stack);
                        collect_val_handles(&exc.context, stack);
                    }
                }
            }
            Self::Native(NativeObjKind::Module { attrs, .. }) => {
                attrs.values().for_each(|v| collect_val_handles(v, stack));
            }
            Self::Native(NativeObjKind::Event(ev)) => {
                ev.fields
                    .values()
                    .for_each(|v| collect_val_handles(v, stack));
            }
            Self::Native(NativeObjKind::Menu(m)) => {
                m.callback
                    .iter()
                    .for_each(|v| collect_val_handles(v, stack));
            }
            Self::Slice(parts) => all(&parts[..], stack),
            Self::Property(parts) => all(&parts[..], stack),
            Self::Iter(it) => it.iter.trace(stack),
            Self::Generator(g) => {
                if let GenState::Waiting { values, frame, .. } = &g.state {
                    all(values, stack);
                    stack.extend(frame.names);
                }
                g.handled.iter().for_each(|v| collect_val_handles(v, stack));
            }
            Self::View { dict, .. } => stack.push(*dict),
            Self::StaticMethod(v) | Self::ClassMethod(v) | Self::Cell(v) => {
                collect_val_handles(v, stack);
            }
            Self::Super {
                class,
                receiver,
                kind,
            } => {
                stack.extend([*class, *kind]);
                collect_val_handles(receiver, stack);
            }
            Self::Alias(alias) => {
                collect_val_handles(&alias.origin, stack);
                all(&alias.args, stack);
            }
            Self::Names(attrs) => {
                attrs
                    .iter()
                    .for_each(|(_, v)| collect_val_handles(v, stack));
            }
            Self::NativeFn(_)
            | Self::Native(_)
            | Self::Builtin(_)
            | Self::BigInt(_)
            | Self::Bytes(_)
            | Self::Range { .. }
            | Self::Lib(_)
            | Self::Ellipsis
            | Self::NotImplemented => {}
        }
    }
}

impl PyIter {
    fn bytes(&self) -> usize {
        match self {
            Self::Seq { of, .. } | Self::Reversed { of, .. } => of.approx_size(),
            Self::Text { text, .. } => text.len(),
            Self::Zip { inners, .. } | Self::Map { inners, .. } => inners.len() * 24,
            _ => 24,
        }
    }

    fn trace(&self, stack: &mut Vec<ObjId>) {
        match self {
            Self::Seq { of, .. } | Self::Reversed { of, .. } | Self::Index { of, .. } => {
                collect_val_handles(of, stack);
            }
            Self::Dict { dict, .. } | Self::ReversedDict { dict, .. } => stack.push(*dict),
            Self::Set { set: of, .. } | Self::Deque { of, .. } => stack.push(*of),
            Self::Enumerate { inner, next } => {
                collect_val_handles(inner, stack);
                collect_val_handles(next, stack);
            }
            Self::Zip { inners, .. } => {
                inners.iter().for_each(|v| collect_val_handles(v, stack));
            }
            Self::Map { func, inners } => {
                collect_val_handles(func, stack);
                inners.iter().for_each(|v| collect_val_handles(v, stack));
            }
            Self::Filter { func, inner } => {
                collect_val_handles(func, stack);
                collect_val_handles(inner, stack);
            }
            Self::Call { func, until } => {
                collect_val_handles(func, stack);
                collect_val_handles(until, stack);
            }
            Self::Range { .. } | Self::Text { .. } | Self::Bytes { .. } | Self::Done => {}
        }
    }
}

#[derive(Debug)]
struct Slot {
    obj: Option<HeapObj>,
    /// The count of objects when it was made.
    born: u64,
}

// Every object takes as much as the largest kind, so what is large is in a box.
const _: () = assert!(size_of::<Slot>() <= 96);

/// Owned object arena with exact memory cap tracking and mark-and-sweep GC.
#[derive(Debug)]
pub struct Heap {
    slots: Vec<Slot>,
    free_list: Vec<usize>,
    live_count: usize,
    approx_bytes: usize,
    max_bytes: usize,
    born: u64,
    /// The bytes of what was made since the last collection.
    fresh: usize,
    /// The bytes of the interpreter itself.
    base: usize,
    /// While something is made for the interpreter itself: the bytes of the plugin.
    before: Option<usize>,
}

impl Heap {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            slots: Vec::with_capacity(256),
            free_list: Vec::new(),
            live_count: 0,
            approx_bytes: 0,
            max_bytes: max_bytes.max(65_536),
            born: 0,
            fresh: 0,
            base: 0,
            before: None,
        }
    }

    /// The bytes of what the plugin made.
    pub fn approx_bytes(&self) -> usize {
        match self.before {
            Some(_) => 0,
            None => self.all_bytes().saturating_sub(self.base),
        }
    }

    fn all_bytes(&self) -> usize {
        self.approx_bytes + (self.slots.len() - self.free_list.len()) * 16
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn live_count(&self) -> usize {
        self.live_count
    }

    /// How many objects were ever made.
    pub fn born(&self) -> u64 {
        self.born
    }

    /// The bytes of what was made since the last collection.
    pub fn fresh(&self) -> usize {
        self.fresh
    }

    /// What comes from now on belongs to the interpreter and not to the plugin. `false`: it does so
    /// already.
    pub fn begin_free(&mut self) -> bool {
        let first = self.before.is_none();
        if first {
            self.before = Some(self.approx_bytes());
        }
        first
    }

    pub fn end_free(&mut self) {
        if let Some(plugin) = self.before.take() {
            self.base = self.all_bytes().saturating_sub(plugin);
            self.fresh = 0;
        }
    }

    pub fn slots(&self) -> usize {
        self.slots.len()
    }

    /// An object that is there already takes `bytes` more.
    #[inline]
    pub fn grow(&mut self, bytes: usize) {
        self.approx_bytes = self.approx_bytes.saturating_add(bytes);
        self.fresh = self.fresh.saturating_add(bytes);
    }

    #[inline]
    pub fn shrink(&mut self, bytes: usize) {
        self.approx_bytes = self.approx_bytes.saturating_sub(bytes);
    }

    /// `size` is its [`approx_size`](HeapObj::approx_size); who calls has looked whether there is
    /// room for it.
    pub fn put(&mut self, obj: HeapObj, size: usize) -> ObjId {
        self.approx_bytes = self.approx_bytes.saturating_add(size);
        self.fresh = self.fresh.saturating_add(size + 16);
        self.live_count += 1;
        self.born += 1;
        let slot = Slot {
            obj: Some(obj),
            born: self.born,
        };
        if let Some(idx) = self.free_list.pop() {
            self.slots[idx] = slot;
            ObjId(idx)
        } else {
            let idx = self.slots.len();
            self.slots.push(slot);
            ObjId(idx)
        }
    }

    #[inline]
    pub fn get(&self, id: ObjId) -> Option<&HeapObj> {
        self.slots.get(id.0).and_then(|slot| slot.obj.as_ref())
    }

    #[inline]
    pub fn get_mut(&mut self, id: ObjId) -> Option<&mut HeapObj> {
        self.slots.get_mut(id.0).and_then(|slot| slot.obj.as_mut())
    }

    /// The object behind a value.
    #[inline]
    pub fn of(&self, val: &PyVal) -> Option<&HeapObj> {
        match val {
            PyVal::Handle(id) => self.get(*id),
            _ => None,
        }
    }

    /// Every value that is there.
    pub fn all(&self) -> Vec<PyVal> {
        let slots = self.slots.iter().enumerate();
        let there = slots.filter(|(_, slot)| slot.obj.is_some());
        there.map(|(at, _)| PyVal::Handle(ObjId(at))).collect()
    }

    /// Recomputes live bytes and sweeps unreachable objects. What was made up to `old` stays.
    pub fn gc_collect(&mut self, roots: &[PyVal], old: u64) {
        let mut marked = vec![false; self.slots.len()];
        let mut stack = Vec::new();
        for r in roots {
            collect_val_handles(r, &mut stack);
        }
        if old > 0 {
            let old = |slot: &Slot| slot.obj.is_some() && slot.born <= old;
            let slots = self.slots.iter().enumerate();
            stack.extend(slots.filter(|(_, slot)| old(slot)).map(|(at, _)| ObjId(at)));
        }
        while let Some(id) = stack.pop() {
            match marked.get_mut(id.0) {
                Some(mark) if !*mark => *mark = true,
                _ => continue,
            }
            if let Some(obj) = self.get(id) {
                obj.trace_children(&mut stack);
            }
        }

        let mut new_bytes = 0usize;
        let mut new_live = 0usize;
        self.free_list.clear();
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            match &slot.obj {
                Some(obj) if marked[idx] => {
                    new_bytes = new_bytes.saturating_add(obj.approx_size());
                    new_live += 1;
                }
                _ => {
                    slot.obj = None;
                    self.free_list.push(idx);
                }
            }
        }
        // What is made next goes to the front.
        self.free_list.reverse();
        self.approx_bytes = new_bytes;
        self.live_count = new_live;
        self.fresh = 0;
    }
}

pub fn collect_val_handles(val: &PyVal, out: &mut Vec<ObjId>) {
    match val {
        PyVal::Handle(id) => out.push(*id),
        PyVal::Tuple(items) if items.has_handles() => {
            for it in items {
                collect_val_handles(it, out);
            }
        }
        _ => {}
    }
}

fn collect_key_handles(key: &PyKey, out: &mut Vec<ObjId>) {
    match key {
        PyKey::Object(key) => {
            out.push(key.id);
            match &key.same {
                Same::Frozen(items) => {
                    for it in items {
                        collect_key_handles(it, out);
                    }
                }
                Same::Value(inner) => collect_key_handles(inner, out),
                _ => {}
            }
        }
        PyKey::Tuple(items) => {
            for it in items {
                collect_key_handles(it, out);
            }
        }
        _ => {}
    }
}
