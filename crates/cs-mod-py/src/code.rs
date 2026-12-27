//! What the compiler makes of a plugin and [`crate::run`] works off.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ast::{BinOp, CmpOp, UnaryOp};
use crate::bigint::BigInt;
use crate::value::{Name, PyVal, UNBOUND};

/// One step. The number in it is a place in the lists of [`Code`], of a variable, or in the steps.
///
/// What a step takes from the stack stands before the arrow, the top at the right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Const(u32),
    Big(u32),
    None,
    Bool(bool),
    Ellipsis,
    /// `a -> `
    Pop,
    /// `a -> a a`
    Dup,
    /// `a b -> a b a b`
    Dup2,
    /// `a b -> b a`
    Swap,
    /// `a b c -> c a b`
    Rot3,
    /// Copies what is so many places below the top.
    Over(u32),
    LoadFast(u32),
    StoreFast(u32),
    DeleteFast(u32),
    /// Puts the variable into a cell.
    MakeCell(u32),
    /// A new cell for a variable of a comprehension.
    NewCell(u32),
    /// Pushes the cell itself.
    LoadCell(u32),
    LoadDeref(u32),
    StoreDeref(u32),
    DeleteDeref(u32),
    LoadGlobal(u32),
    StoreGlobal(u32),
    DeleteGlobal(u32),
    /// In the body of a class: the name there, else the global variable. The one is a place in the
    /// names, the other in the globals.
    LoadName(u16, u32),
    /// The same, else the variable in a cell.
    LoadNameDeref(u16, u32),
    StoreName(u32),
    DeleteName(u32),
    /// Keeps the text of an annotation of a class: `text -> `
    Annotate(u32),
    /// `object -> value`
    LoadAttr(u32),
    /// `value object -> `
    StoreAttr(u32),
    DeleteAttr(u32),
    /// `object -> function object`, or `value nothing` if it is no method.
    LoadMethod(u32),
    /// For a call without a method.
    Nothing,
    /// `object index -> value`
    GetItem,
    /// `value object index -> `
    SetItem,
    DelItem,
    /// `object from to step -> value`
    GetSlice,
    /// `value object from to step -> `
    SetSlice,
    DelSlice,
    BuildSlice,
    Binary(BinOp),
    InPlace(BinOp),
    Unary(UnaryOp),
    Compare(CmpOp),
    Jump(u32),
    /// The same to a step before it, where the memory may be cleared.
    JumpBack(u32),
    JumpIfFalse(u32),
    JumpIfTrue(u32),
    /// Jumps and keeps the value, or drops it and goes on.
    JumpIfFalseOrPop(u32),
    JumpIfTrueOrPop(u32),
    /// Jumps if it is `None`, which it takes.
    JumpIfNone(u32),
    GetIter,
    /// `iterator -> iterator value`, or jumps without both.
    ForIter(u32),
    BuildList(u32),
    BuildTuple(u32),
    BuildSet(u32),
    /// `key value key value... -> dict`
    BuildDict(u32),
    /// `value -> `: to the list so many places below.
    ListAppend(u32),
    SetAdd(u32),
    /// `key value -> `
    DictAdd(u32),
    /// `list values -> list`
    ListExtend,
    /// The same for the `*values` of a call.
    ArgsExtend,
    SetExtend,
    DictExtend,
    ListToTuple,
    /// Joins so many texts.
    BuildText(u32),
    /// The letter after `!` (0 is none), and whether a format is on the top.
    Format(u8, bool),
    /// `function object args... -> value`
    Call(u32),
    /// The same with the names of the last arguments, which are a place in the names of calls.
    CallNamed(u16, u32),
    /// `function object list dict -> value`
    CallSpread,
    /// `dict value -> dict`: adds the `**value` of a call.
    SpreadNamed,
    /// `defaults(tuple) named_defaults(tuple) cells(tuple) -> function`
    MakeFunction(u32),
    /// `function(body) bases(list) named(dict) -> class`
    BuildClass(u32),
    Return,
    /// `value -> sent`
    Yield,
    /// `iterator value -> iterator given`, or jumps with `result`.
    Send(u32),
    /// `exception cause -> `
    Raise(u8),
    /// `before exception -> `
    Reraise,
    /// `exception -> before exception`: it is being handled from here on.
    PushExc,
    /// `before -> `
    PopExc,
    /// Pushes what is at this place of the stack of the function.
    LoadTemp(u32),
    /// The exception at this place is the one being handled again.
    RestoreExc(u32),
    /// Leaves so many values on the stack of the function.
    Truncate(u32),
    /// `exception class -> exception bool`
    MatchExc,
    /// `message -> `: raises an AssertionError; `false` without a message.
    AssertFail(bool),
    /// The same for a comparison without a message, whose two values are on the stack: a test of a
    /// plugin names them.
    AssertCompared(CmpOp),
    /// `manager -> exit value`, with what `__enter__` gave.
    WithEnter,
    /// `exit before exception -> exit before exception exit class exception None`
    WithExcept,
    UnpackSeq(u32),
    /// So many before and after the star.
    UnpackStar(u16, u16),
    Import(u32),
    /// `module -> module value`
    ImportFrom(u32),
    ImportStar,
    /// `value -> value bool`: a sequence of this length, or of at least this length.
    MatchSeq(u32, bool),
    /// `value -> value bool`
    MatchMap,
    /// `value keys(tuple) -> value values(tuple) or None`
    MatchKeys,
    /// `value class -> values(tuple) or None`: so many by their place, and the names of the others.
    MatchClass(u16, u32),
    /// `value keys(tuple) -> dict`: what is left.
    MatchRest,
}

/// The parameters of a function.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub positional: Vec<Name>,
    /// So many of them have no name for the caller.
    pub only_positional: usize,
    pub only_named: Vec<Name>,
    pub vararg: Option<Name>,
    pub kwarg: Option<Name>,
}

impl Params {
    /// How many variables they are.
    pub fn count(&self) -> usize {
        let stars = usize::from(self.vararg.is_some()) + usize::from(self.kwarg.is_some());
        self.positional.len() + self.only_named.len() + stars
    }
}

/// Where the steps `from..to` go on when there is an exception: at `target`, with `depth` values
/// left on the stack.
#[derive(Debug, Clone, Copy)]
pub struct Guard {
    pub from: u32,
    pub to: u32,
    pub target: u32,
    pub depth: u32,
}

/// The code of a function, a class body or a file.
#[derive(Debug, Default)]
pub struct Code {
    pub name: Name2,
    pub qualname: Name2,
    pub file: Name2,
    pub line: usize,
    pub ops: Vec<Op>,
    /// The line of each step.
    pub lines: Vec<u32>,
    pub consts: Vec<PyVal>,
    pub bigs: Vec<BigInt>,
    pub names: Vec<Name>,
    /// The names of the arguments of calls.
    pub named: Vec<Box<[Name]>>,
    pub codes: Vec<Arc<Code>>,
    pub guards: Vec<Guard>,
    pub params: Arc<Params>,
    /// The names of all its variables: parameters, others, and those of the functions around it.
    pub locals: Vec<Name>,
    /// So many of the `locals`, right after the parameters, come from the functions around it.
    pub free: usize,
    pub generator: bool,
    pub is_class: bool,
    /// The text in its first line.
    pub doc: Option<String>,
    /// Its parameters fill the first variables and nothing has to be put into a cell or list.
    pub plain: bool,
}

impl Code {
    /// The line of the step before `pc`, which is the one that runs.
    pub fn line_of(&self, pc: u32) -> usize {
        let line = self.lines.get((pc as usize).saturating_sub(1));
        line.map_or(self.line, |line| *line as usize)
    }
}

/// A name that is empty by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name2(pub Name);

impl Default for Name2 {
    fn default() -> Self {
        Self(Name::from(""))
    }
}

impl std::ops::Deref for Name2 {
    type Target = Name;

    fn deref(&self) -> &Name {
        &self.0
    }
}

/// The global variables of the plugin or of a module of Python.
#[derive(Debug, Clone, Default)]
pub struct Globals {
    names: Vec<String>,
    pub values: Vec<PyVal>,
    /// The builtin with the same name, or unbound.
    pub builtins: Vec<PyVal>,
    places: HashMap<String, u32>,
}

impl Globals {
    /// The place of a variable, which it gets if it has none.
    pub fn place(&mut self, name: &str) -> u32 {
        if let Some(at) = self.places.get(name) {
            return *at;
        }
        let at = self.names.len() as u32;
        self.names.push(name.to_string());
        self.values.push(UNBOUND);
        self.builtins.push(UNBOUND);
        self.places.insert(name.to_string(), at);
        at
    }

    pub fn find(&self, name: &str) -> Option<u32> {
        self.places.get(name).copied()
    }

    pub fn name(&self, at: u32) -> &str {
        &self.names[at as usize]
    }

    pub fn get(&self, name: &str) -> Option<&PyVal> {
        let value = &self.values[*self.places.get(name)? as usize];
        (!value.is_unbound()).then_some(value)
    }

    /// Those that have a value, in the order in which the file names them.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &PyVal)> {
        let all = self.names.iter().zip(&self.values);
        all.filter(|(_, value)| !value.is_unbound())
    }

    pub fn insert(&mut self, name: String, value: PyVal) {
        let at = self.place(&name);
        self.values[at as usize] = value;
    }

    /// The bytes of the names, of which there may be more than values.
    pub fn bytes(&self) -> usize {
        let names: usize = self.names.iter().map(|n| 24 + n.len()).sum();
        let one = |v: &PyVal| v.approx_size() - 24;
        names + self.values.iter().map(one).sum::<usize>()
    }

    /// The names, for the same places in another interpreter.
    pub fn layout(&self) -> &[String] {
        &self.names
    }
}
