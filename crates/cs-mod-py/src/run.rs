//! Works off the steps of [`Code`]: one loop for all Python functions, which have their variables
//! and values on one stack. Only what a function of the interpreter calls runs in a loop of its own.

use std::sync::Arc;

use crate::ast::{BinOp, CmpOp};
use crate::builtins::Args;
use crate::code::{Code, Op};
use crate::error::{PyError, Raised};
use crate::value::{
    Attrs, GenState, Has, HeapObj, Inner, IterObj, Name, ObjId, PyFunc, PyGen, PyIter, PyVal,
    UNBOUND,
};
use crate::vm::{Host, MAX_CALL_DEPTH, MAX_NESTED, PyVm, Res};

/// Where the end of a function goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ret {
    /// The value goes on the stack of the caller.
    Push,
    /// It was the `__init__` of this new object, which is the value.
    Init(ObjId),
    /// A generator in a `for`, which goes on at `end` after the last value.
    For { of: ObjId, end: u32 },
    /// A generator in a `yield from`.
    Send { of: ObjId, end: u32 },
    /// The end of the loop, for who called it.
    Out,
    /// The same for a generator.
    Gen(ObjId),
}

/// A function that runs.
#[derive(Debug, Clone)]
pub struct Frame {
    pub code: Arc<Code>,
    /// The next step.
    pub pc: u32,
    /// The stack is cut off here when it ends.
    pub start: u32,
    /// Its variables begin here, and its values after them.
    pub base: u32,
    /// Whose global variables it has, see `PyFunc::space`.
    pub space: u32,
    /// The variables of the body of a class.
    pub names: Option<ObjId>,
    pub ret: Ret,
    /// In a generator: the exception that its caller handles.
    pub outer: Option<PyVal>,
}

impl Frame {
    pub(crate) fn root(&self) -> Option<PyVal> {
        let id = match self.ret {
            Ret::Init(id) | Ret::For { of: id, .. } | Ret::Send { of: id, .. } | Ret::Gen(id) => {
                Some(id)
            }
            Ret::Push | Ret::Out => self.names,
        };
        id.map(PyVal::Handle)
    }
}

/// Whether a step changed the frame that runs.
#[derive(PartialEq)]
pub(crate) enum Next {
    Same,
    Frame,
}

/// The bytes of texts and tuples.
fn weight(values: &[PyVal]) -> usize {
    let one = |v: &PyVal| match v {
        PyVal::Str(text) => text.len(),
        PyVal::Tuple(_) => v.approx_size(),
        _ => 0,
    };
    values.iter().map(one).sum()
}

fn whole(op: BinOp, a: i64, b: i64) -> Option<PyVal> {
    let value = match op {
        BinOp::Add => a.checked_add(b)?,
        BinOp::Sub => a.checked_sub(b)?,
        BinOp::Mul => a.checked_mul(b)?,
        BinOp::Div if b != 0 && a.unsigned_abs() < 1 << 53 && b.unsigned_abs() < 1 << 53 => {
            return Some(PyVal::Float(a as f64 / b as f64));
        }
        BinOp::FloorDiv if b > 0 => a.div_euclid(b),
        BinOp::Mod if b > 0 => a.rem_euclid(b),
        BinOp::BitAnd => a & b,
        BinOp::BitOr => a | b,
        BinOp::BitXor => a ^ b,
        BinOp::RShift if (0..64).contains(&b) => a >> b,
        BinOp::LShift if (0..32).contains(&b) && a.unsigned_abs() < 1 << 30 => a << b,
        _ => return None,
    };
    Some(PyVal::Int(value))
}

fn fraction(op: BinOp, a: f64, b: f64) -> Option<PyVal> {
    Some(PyVal::Float(match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div if b != 0.0 => a / b,
        _ => return None,
    }))
}

fn ordered<T: PartialOrd>(op: CmpOp, a: &T, b: &T) -> Option<bool> {
    Some(match op {
        CmpOp::Eq => a == b,
        CmpOp::NotEq => a != b,
        CmpOp::Lt => a < b,
        CmpOp::LtE => a <= b,
        CmpOp::Gt => a > b,
        CmpOp::GtE => a >= b,
        _ => return None,
    })
}

/// Texts longer than this are counted when they are copied.
pub(crate) const LONG: usize = 128;

impl PyVm {
    #[inline]
    pub(crate) fn pop(&mut self) -> PyVal {
        self.stack.pop().unwrap_or(PyVal::None)
    }

    #[inline]
    pub(crate) fn push(&mut self, value: PyVal) {
        self.stack.push(value);
    }

    /// The last `count` values.
    pub(crate) fn pop_many(&mut self, count: usize) -> Vec<PyVal> {
        let from = self.stack.len().saturating_sub(count);
        self.stack.split_off(from)
    }

    /// A value that was copied; a long text counts.
    #[inline]
    pub(crate) fn copied(&mut self, value: PyVal) -> Res {
        if let PyVal::Str(text) = &value
            && text.len() > LONG
        {
            self.made(text.len())?;
        }
        Ok(value)
    }

    /// A value that a function gave; a long text counts from here on.
    #[inline]
    pub(crate) fn counted(&mut self, value: PyVal) -> Res {
        if let PyVal::Str(text) = &value
            && text.len() > LONG
        {
            self.count(text.len())?;
        }
        Ok(value)
    }

    pub(crate) fn push_frame(&mut self, frame: Frame) -> Res<()> {
        if self.frames.len() >= MAX_CALL_DEPTH {
            self.stack.truncate(frame.start as usize);
            return Err(self.too_deep());
        }
        self.frames.push(frame);
        Ok(())
    }

    pub(crate) fn drop_frame(&mut self) {
        if let Some(frame) = self.frames.pop() {
            self.stack.truncate(frame.start as usize);
        }
    }

    /// Runs until there are only `floor` frames.
    pub(crate) fn run(&mut self, floor: usize, mut host: Host) -> Res {
        loop {
            match self.steps(floor, host.as_deref_mut()) {
                Ok(value) => return Ok(value),
                Err(error) => self.unwind(error, floor)?,
            }
        }
    }

    /// Looks for who handles the error; `Err` if nobody above `floor` does.
    fn unwind(&mut self, mut error: PyError, floor: usize) -> Res<()> {
        while self.frames.len() > floor {
            let at = self.pc.saturating_sub(1);
            let last = self.frames.len() - 1;
            let frame = &self.frames[last];
            let guard = frame.code.guards.iter().find(|g| g.from <= at && at < g.to);
            if let (Some(guard), PyError::Runtime { .. }) = (guard, &error) {
                let depth = frame.base as usize + frame.code.locals.len() + guard.depth as usize;
                let target = guard.target;
                match self.exception_of(error) {
                    Ok(value) => {
                        self.stack.truncate(depth);
                        self.stack.push(value);
                        self.frames[last].pc = target;
                        return Ok(());
                    }
                    Err(worse) => {
                        error = worse;
                        continue;
                    }
                }
            }
            if let Some(frame) = self.frames.pop() {
                self.stack.truncate(frame.start as usize);
                if let Ret::For { of, .. } | Ret::Send { of, .. } | Ret::Gen(of) = frame.ret {
                    self.end_generator(of, frame.outer);
                    if error.exception_kind() == "StopIteration" {
                        error = self.stop_in_generator(error);
                    }
                }
            }
            if let Some(frame) = self.frames.last() {
                self.pc = frame.pc;
            }
        }
        Err(error)
    }

    fn end_generator(&mut self, of: ObjId, outer: Option<PyVal>) {
        self.active_exc = outer;
        if let Some(HeapObj::Generator(generator)) = self.heap.get_mut(of) {
            generator.state = GenState::Done;
            generator.handled = None;
        }
    }

    /// `StopIteration` in a generator does not end the loop over it.
    fn stop_in_generator(&mut self, error: PyError) -> PyError {
        let frames = error.frames().to_vec();
        let text = PyVal::text("generator raised StopIteration");
        let cause = self.exception_of(error).unwrap_or(PyVal::None);
        match self.new_exception("RuntimeError", vec![text], frames) {
            Ok(value) => {
                self.set_cause(&value, cause);
                self.error_of(&value)
            }
            Err(error) => error,
        }
    }

    fn unbound(&self, code: &Code, slot: u32) -> PyError {
        let name = &code.locals[slot as usize];
        let first = code.params.count();
        if !(first..first + code.free).contains(&(slot as usize)) {
            let why = format!(
                "cannot access local variable '{name}' where it is not associated with a value"
            );
            return self.runtime_err("UnboundLocalError", why);
        }
        let why = format!(
            "cannot access free variable '{name}' where it is not associated with a value in enclosing scope"
        );
        self.runtime_err("NameError", why)
    }

    fn cell(&self, at: usize) -> Option<&PyVal> {
        match self.heap.of(&self.stack[at]) {
            Some(HeapObj::Cell(value)) if !value.is_unbound() => Some(value),
            _ => None,
        }
    }

    pub(crate) fn no_name(&self, name: &str) -> PyError {
        self.runtime_err("NameError", format!("name '{name}' is not defined"))
    }

    #[inline(never)]
    fn steps(&mut self, floor: usize, mut host: Host) -> Res {
        'frame: loop {
            let Some(frame) = self.frames.last() else {
                return Ok(PyVal::None);
            };
            let code = Arc::clone(&frame.code);
            let (base, space) = (frame.base as usize, frame.space);
            let mut pc = frame.pc as usize;
            loop {
                let op = code.ops[pc];
                pc += 1;
                self.pc = pc as u32;
                match self.fuel_remaining {
                    0 => self.slow_step()?,
                    _ => self.fuel_remaining -= 1,
                }
                match op {
                    Op::LoadFast(slot) => {
                        let value = &self.stack[base + slot as usize];
                        if let PyVal::Int(n) = *value {
                            self.stack.push(PyVal::Int(n));
                            continue;
                        }
                        let value = value.clone();
                        match &value {
                            PyVal::Handle(_) if value.is_unbound() => {
                                return Err(self.unbound(&code, slot));
                            }
                            PyVal::Str(_) => {
                                let value = self.copied(value)?;
                                self.stack.push(value);
                            }
                            _ => self.stack.push(value),
                        }
                    }
                    Op::StoreFast(slot) => {
                        let value = self.pop();
                        self.stack[base + slot as usize] = value;
                    }
                    Op::Const(at) => {
                        let value = &code.consts[at as usize];
                        if let PyVal::Int(n) = *value {
                            self.stack.push(PyVal::Int(n));
                            continue;
                        }
                        let value = self.copied(value.clone())?;
                        self.stack.push(value);
                    }
                    Op::None => self.stack.push(PyVal::None),
                    Op::Bool(b) => self.stack.push(PyVal::Bool(b)),
                    Op::Nothing => self.stack.push(UNBOUND),
                    Op::Pop => {
                        self.stack.pop();
                    }
                    Op::LoadGlobal(at) => {
                        let globals = self.space(space);
                        let mut value = &globals.values[at as usize];
                        if value.is_unbound() {
                            value = &globals.builtins[at as usize];
                        }
                        if value.is_unbound() {
                            return Err(self.no_name(globals.name(at)));
                        }
                        let value = value.clone();
                        let value = self.copied(value)?;
                        self.stack.push(value);
                    }
                    Op::StoreGlobal(at) => {
                        let value = self.pop();
                        self.space_mut(space).values[at as usize] = value;
                    }
                    Op::LoadDeref(slot) => match self.cell(base + slot as usize) {
                        Some(value) => {
                            let value = value.clone();
                            let value = self.copied(value)?;
                            self.stack.push(value);
                        }
                        None => return Err(self.unbound(&code, slot)),
                    },
                    Op::Binary(op) => {
                        let len = self.stack.len();
                        let fast = match (&self.stack[len - 2], &self.stack[len - 1]) {
                            (PyVal::Int(a), PyVal::Int(b)) => whole(op, *a, *b),
                            (PyVal::Float(a), PyVal::Float(b)) => fraction(op, *a, *b),
                            (PyVal::Float(a), PyVal::Int(b)) => fraction(op, *a, *b as f64),
                            (PyVal::Int(a), PyVal::Float(b)) => fraction(op, *a as f64, *b),
                            _ => None,
                        };
                        if let Some(value) = fast {
                            self.stack.truncate(len - 1);
                            self.stack[len - 2] = value;
                        } else {
                            self.binary_step(op, false, host.as_deref_mut())?;
                        }
                    }
                    Op::InPlace(op) => {
                        let len = self.stack.len();
                        let fast = match (&self.stack[len - 2], &self.stack[len - 1]) {
                            (PyVal::Int(a), PyVal::Int(b)) => whole(op, *a, *b),
                            (PyVal::Float(a), PyVal::Float(b)) => fraction(op, *a, *b),
                            _ => None,
                        };
                        if let Some(value) = fast {
                            self.stack.truncate(len - 1);
                            self.stack[len - 2] = value;
                        } else {
                            self.binary_step(op, true, host.as_deref_mut())?;
                        }
                    }
                    Op::Compare(op) => {
                        let len = self.stack.len();
                        let fast = match (&self.stack[len - 2], &self.stack[len - 1]) {
                            (PyVal::Int(a), PyVal::Int(b)) => ordered(op, a, b),
                            (PyVal::Float(a), PyVal::Float(b)) => ordered(op, a, b),
                            (PyVal::Str(a), PyVal::Str(b)) if a.len().min(b.len()) < 256 => {
                                ordered(op, a, b)
                            }
                            (a, PyVal::None) if op == CmpOp::Is => Some(a.is_none()),
                            (a, PyVal::None) if op == CmpOp::IsNot => Some(!a.is_none()),
                            _ => None,
                        };
                        match fast {
                            Some(value) => {
                                self.stack.truncate(len - 1);
                                self.stack[len - 2] = PyVal::Bool(value);
                            }
                            None => self.compare_step(op, host.as_deref_mut())?,
                        }
                    }
                    Op::Jump(to) => pc = to as usize,
                    Op::JumpBack(to) => {
                        self.safe_point()?;
                        pc = to as usize;
                    }
                    Op::JumpIfFalse(to) => {
                        let value = self.pop();
                        let yes = match value {
                            PyVal::Bool(b) => b,
                            value => self.truth(&value, host.as_deref_mut())?,
                        };
                        if !yes {
                            pc = to as usize;
                        }
                    }
                    Op::JumpIfTrue(to) => {
                        let value = self.pop();
                        let yes = match value {
                            PyVal::Bool(b) => b,
                            value => self.truth(&value, host.as_deref_mut())?,
                        };
                        if yes {
                            pc = to as usize;
                        }
                    }
                    Op::ForIter(end) => {
                        let fast = match self.stack.last() {
                            Some(PyVal::Handle(id)) => match self.heap.get_mut(*id) {
                                Some(HeapObj::Iter(IterObj {
                                    iter: PyIter::Range { next, step, left },
                                    ..
                                })) => match left {
                                    0 => None,
                                    _ => {
                                        let value = *next;
                                        *next = next.wrapping_add(*step);
                                        *left -= 1;
                                        Some(PyVal::Int(value))
                                    }
                                },
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(value) = fast {
                            self.stack.push(value);
                            continue;
                        }
                        self.frame_at(pc);
                        match self.for_step(end, host.as_deref_mut())? {
                            Some(Next::Frame) => continue 'frame,
                            Some(Next::Same) => {}
                            None => pc = end as usize,
                        }
                    }
                    Op::LoadAttr(at) => {
                        self.frame_at(pc);
                        let name = &code.names[at as usize];
                        if self.attr_step(name, host.as_deref_mut())? == Next::Frame {
                            continue 'frame;
                        }
                    }
                    Op::LoadMethod(at) => {
                        self.frame_at(pc);
                        let name = &code.names[at as usize];
                        self.method_step(name, host.as_deref_mut())?;
                    }
                    Op::GetItem => {
                        self.frame_at(pc);
                        self.item_step(host.as_deref_mut())?;
                    }
                    Op::Call(count) => {
                        self.frame_at(pc);
                        let count = count as usize;
                        if self.call_step(count, None, host.as_deref_mut())? == Next::Frame {
                            self.safe_point()?;
                            continue 'frame;
                        }
                    }
                    Op::CallNamed(names, count) => {
                        self.frame_at(pc);
                        let names = Some(&code.named[names as usize][..]);
                        let count = count as usize;
                        if self.call_step(count, names, host.as_deref_mut())? == Next::Frame {
                            self.safe_point()?;
                            continue 'frame;
                        }
                    }
                    Op::Return => {
                        let value = self.pop();
                        let Some(frame) = self.frames.pop() else {
                            return Ok(value);
                        };
                        self.stack.truncate(frame.start as usize);
                        if self.frames.len() == floor {
                            self.yielded = false;
                            if let Ret::Gen(of) = frame.ret {
                                self.end_generator(of, frame.outer);
                            }
                            return Ok(value);
                        }
                        if frame.ret == Ret::Push {
                            self.stack.push(value);
                        } else {
                            self.ended(frame, value)?;
                        }
                        self.safe_point()?;
                        continue 'frame;
                    }
                    Op::Yield => {
                        self.frame_at(pc);
                        let value = self.pop();
                        self.suspend();
                        if self.frames.len() == floor {
                            self.yielded = true;
                            return Ok(value);
                        }
                        self.stack.push(value);
                        continue 'frame;
                    }
                    Op::Send(end) => {
                        self.frame_at(pc);
                        match self.send_step(end, host.as_deref_mut())? {
                            Some(Next::Frame) => continue 'frame,
                            Some(Next::Same) => {}
                            None => pc = end as usize,
                        }
                    }
                    Op::CallSpread => {
                        self.frame_at(pc);
                        if self.spread_step(host.as_deref_mut())? == Next::Frame {
                            self.safe_point()?;
                            continue 'frame;
                        }
                    }
                    Op::JumpIfFalseOrPop(to) | Op::JumpIfTrueOrPop(to) => {
                        let value = self.pop();
                        let yes = self.truth(&value, host.as_deref_mut())?;
                        if yes == matches!(op, Op::JumpIfTrueOrPop(_)) {
                            self.stack.push(value);
                            pc = to as usize;
                        }
                    }
                    Op::JumpIfNone(to) => {
                        if self.pop().is_none() {
                            pc = to as usize;
                        }
                    }
                    other => {
                        self.frame_at(pc);
                        self.other_step(other, &code, base, host.as_deref_mut())?;
                    }
                }
            }
        }
    }

    /// Notes where the frame goes on after what it calls.
    #[inline]
    fn frame_at(&mut self, pc: usize) {
        if let Some(frame) = self.frames.last_mut() {
            frame.pc = pc as u32;
        }
    }

    #[inline(never)]
    fn ended(&mut self, frame: Frame, value: PyVal) -> Res<()> {
        match frame.ret {
            Ret::Push | Ret::Out | Ret::Gen(_) => self.push(value),
            Ret::Init(id) => {
                if !value.is_none() {
                    let of = self.type_name(&value);
                    if let Some(frame) = self.frames.last() {
                        self.pc = frame.pc;
                    }
                    let why = format!("__init__() should return None, not '{of}'");
                    return Err(self.type_err(why));
                }
                self.push(PyVal::Handle(id));
            }
            Ret::For { of, end } => {
                self.end_generator(of, frame.outer);
                self.stack.pop();
                self.frame_at(end as usize);
            }
            Ret::Send { of, end } => {
                self.end_generator(of, frame.outer);
                self.stack.pop();
                self.push(value);
                self.frame_at(end as usize);
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn binary_step(&mut self, op: BinOp, in_place: bool, host: Host) -> Res<()> {
        let b = self.pop();
        let a = self.pop();
        let value = match in_place {
            true => self.in_place(op, a, b, host)?,
            false => self.binary(op, a, b, host)?,
        };
        self.push(value);
        Ok(())
    }

    #[inline(never)]
    fn compare_step(&mut self, op: CmpOp, host: Host) -> Res<()> {
        let b = self.pop();
        let a = self.pop();
        let value = self.compare(op, &a, &b, host)?;
        self.push(value);
        Ok(())
    }

    #[inline(never)]
    fn item_step(&mut self, host: Host) -> Res<()> {
        let index = self.pop();
        let object = self.pop();
        let value = self.get_item(&object, &index, host)?;
        self.push(value);
        Ok(())
    }

    // Iterators

    /// `None`: there is nothing more, and the iterator is gone from the stack.
    #[inline(never)]
    fn for_step(&mut self, end: u32, host: Host) -> Res<Option<Next>> {
        let Some(it) = self.stack.last().cloned() else {
            return Ok(None);
        };
        if let PyVal::Handle(of) = it
            && matches!(self.heap.get(of), Some(HeapObj::Generator(_)))
        {
            if self.resume(of, PyVal::None, Ret::For { of, end })? {
                return Ok(Some(Next::Frame));
            }
            self.stack.pop();
            return Ok(None);
        }
        match self.next(&it, host)? {
            Some(value) => {
                self.push(value);
                Ok(Some(Next::Same))
            }
            None => {
                self.stack.pop();
                Ok(None)
            }
        }
    }

    #[inline(never)]
    fn send_step(&mut self, end: u32, mut host: Host) -> Res<Option<Next>> {
        let value = self.pop();
        let Some(it) = self.stack.last().cloned() else {
            return Ok(None);
        };
        if let PyVal::Handle(of) = it
            && matches!(self.heap.get(of), Some(HeapObj::Generator(_)))
        {
            if self.resume(of, value, Ret::Send { of, end })? {
                return Ok(Some(Next::Frame));
            }
            self.stack.pop();
            self.push(PyVal::None);
            return Ok(None);
        }
        let given = if value.is_none() {
            self.next(&it, host)?
        } else {
            let send = self.get_attr(&it, "send", host.as_deref_mut())?;
            Some(self.call1(&send, value, host)?)
        };
        match given {
            Some(value) => {
                self.push(value);
                Ok(Some(Next::Same))
            }
            None => {
                self.stack.pop();
                self.push(PyVal::None);
                Ok(None)
            }
        }
    }

    // Generators

    /// Puts the frame of a generator on the stack. `false`: it has ended before.
    pub(crate) fn resume(&mut self, of: ObjId, value: PyVal, ret: Ret) -> Res<bool> {
        let Some(HeapObj::Generator(generator)) = self.heap.get_mut(of) else {
            return Ok(false);
        };
        if let GenState::Waiting { started: false, .. } = &generator.state
            && !value.is_none()
        {
            let why = "can't send non-None value to a just-started generator";
            return Err(self.type_err(why));
        }
        match std::mem::replace(&mut generator.state, GenState::Running) {
            GenState::Running => Err(self.value_err("generator already executing")),
            GenState::Done => {
                generator.state = GenState::Done;
                Ok(false)
            }
            GenState::Waiting {
                mut frame,
                mut values,
                started,
            } => {
                let handled = generator.handled.take();
                self.heap.shrink(weight(&values));
                frame.start = self.stack.len() as u32;
                frame.base = frame.start;
                frame.ret = ret;
                frame.outer = self.active_exc.clone();
                self.stack.append(&mut values);
                if started {
                    self.stack.push(value);
                }
                if let Err(error) = self.push_frame(*frame) {
                    // It is not over: it never came to run.
                    if let Some(HeapObj::Generator(generator)) = self.heap.get_mut(of) {
                        generator.state = GenState::Done;
                    }
                    return Err(error);
                }
                if handled.is_some() {
                    self.active_exc = handled;
                }
                Ok(true)
            }
        }
    }

    /// Takes the last frame, which is that of a generator, off the stack.
    fn suspend(&mut self) {
        let Some(mut frame) = self.frames.pop() else {
            return;
        };
        let values = self.stack.split_off(frame.start as usize);
        let outer = frame.outer.take();
        let id = |v: &Option<PyVal>| match v {
            Some(PyVal::Handle(id)) => Some(*id),
            _ => None,
        };
        let handled = std::mem::replace(&mut self.active_exc, outer);
        let handled = handled.filter(|h| id(&Some(h.clone())) != id(&self.active_exc));
        if let Ret::For { of, .. } | Ret::Send { of, .. } | Ret::Gen(of) = frame.ret {
            self.heap.grow(weight(&values));
            if let Some(HeapObj::Generator(generator)) = self.heap.get_mut(of) {
                generator.handled = handled;
                generator.state = GenState::Waiting {
                    frame: Box::new(frame),
                    values,
                    started: true,
                };
            }
        }
    }

    /// The next value of a generator for a function of the interpreter; `Err` in the second place
    /// is the value of its `return`.
    pub(crate) fn advance(
        &mut self,
        of: ObjId,
        value: PyVal,
        host: Host,
    ) -> Res<Result<PyVal, PyVal>> {
        if let Some(frame) = self.frames.last_mut() {
            frame.pc = self.pc;
        }
        if !self.resume(of, value, Ret::Gen(of))? {
            return Ok(Err(PyVal::None));
        }
        let value = self.run_nested(host)?;
        Ok(match self.yielded {
            true => Ok(value),
            false => Err(value),
        })
    }

    /// Raises an exception in a generator where it stands.
    pub(crate) fn throw(
        &mut self,
        of: ObjId,
        error: PyError,
        mut host: Host,
    ) -> Res<Result<PyVal, PyVal>> {
        let (inner, end) = match self.heap.get(of) {
            Some(HeapObj::Generator(PyGen {
                state:
                    GenState::Waiting {
                        frame,
                        values,
                        started: true,
                    },
                ..
            })) => {
                let at = frame.pc as usize;
                match (at.checked_sub(2).map(|n| frame.code.ops[n]), values.last()) {
                    (Some(Op::Send(end)), Some(inner)) => (Some(inner.clone()), end),
                    _ => (None, 0),
                }
            }
            Some(HeapObj::Generator(PyGen {
                state: GenState::Waiting { started: false, .. },
                ..
            })) => {
                self.end_generator(of, self.active_exc.clone());
                return Err(error);
            }
            Some(HeapObj::Generator(PyGen {
                state: GenState::Running,
                ..
            })) => return Err(self.value_err("generator already executing")),
            _ => return Err(error),
        };
        let mut raised = Some(error);
        let mut given = PyVal::None;
        // It waits in a `yield from`: the exception goes to that one first.
        if let Some(PyVal::Handle(sub)) = inner
            && matches!(self.heap.get(sub), Some(HeapObj::Generator(_)))
            && let Some(error) = raised.take()
        {
            if error.exception_kind() == "GeneratorExit" {
                self.close(sub, host.as_deref_mut())?;
                raised = Some(error);
            } else {
                match self.throw(sub, error, host.as_deref_mut()) {
                    Ok(Ok(value)) => return Ok(Ok(value)),
                    Ok(Err(value)) => given = value,
                    Err(error) => raised = Some(error),
                }
            }
        }
        if let Some(frame) = self.frames.last_mut() {
            frame.pc = self.pc;
        }
        if !self.resume(of, PyVal::None, Ret::Gen(of))? {
            return Ok(Err(PyVal::None));
        }
        match raised {
            None => {
                // The one inside has ended with a value: on after the `yield from`.
                self.stack.pop();
                self.stack.pop();
                self.stack.push(given);
                self.frame_at(end as usize);
            }
            Some(error) => {
                let floor = self.frames.len() - 1;
                let pc = self.pc;
                self.pc = self.frames[floor].pc;
                let handled = self.unwind(error, floor);
                self.pc = pc;
                handled?;
            }
        }
        let value = self.run_nested(host)?;
        Ok(match self.yielded {
            true => Ok(value),
            false => Err(value),
        })
    }

    pub(crate) fn close(&mut self, of: ObjId, host: Host) -> Res {
        let error = self.err_with("GeneratorExit", Vec::new());
        match self.throw(of, error, host) {
            Ok(Ok(_)) => Err(self.runtime_err("RuntimeError", "generator ignored GeneratorExit")),
            Ok(Err(value)) => Ok(value),
            Err(error) if matches!(error.exception_kind(), "GeneratorExit" | "StopIteration") => {
                Ok(PyVal::None)
            }
            Err(error) => Err(error),
        }
    }

    // Calls

    /// The arguments on the stack from `at + 1` on, the first of which may be missing.
    fn args_from(&mut self, at: usize, names: Option<&[Name]>) -> Args {
        let mut pos = self.stack.split_off(at + 1);
        let mut named = Vec::new();
        if let Some(names) = names {
            let values = pos.split_off(pos.len() - names.len());
            named = names.iter().cloned().zip(values).collect();
        }
        if pos.first().is_some_and(PyVal::is_unbound) {
            pos.remove(0);
        }
        Args { pos, named }
    }

    #[inline(never)]
    pub(crate) fn call_step(
        &mut self,
        count: usize,
        names: Option<&[Name]>,
        host: Host,
    ) -> Res<Next> {
        let at = self.stack.len() - count - 2;
        let mut ret = Ret::Push;
        loop {
            let PyVal::Handle(id) = self.stack[at] else {
                return Err(self.not_callable(&self.stack[at]));
            };
            match self.heap.get(id) {
                Some(HeapObj::Function(f)) => {
                    let method = !self.stack[at + 1].is_unbound();
                    let given = count + usize::from(method);
                    let wanted = f.params.positional.len();
                    let missing = wanted.wrapping_sub(given);
                    if names.is_none() && f.code.plain && missing <= f.defaults.len() {
                        let code = Arc::clone(&f.code);
                        let space = f.space;
                        let base = at + 2 - usize::from(method);
                        let mut long = 0;
                        if missing > 0 {
                            let given = &f.defaults[f.defaults.len() - missing..];
                            let texts = given.iter().filter_map(PyVal::as_str);
                            long = texts.map(str::len).filter(|len| *len > LONG).sum();
                            self.stack.extend(given.iter().cloned());
                        }
                        self.stack.extend(f.cells.iter().map(|c| PyVal::Handle(*c)));
                        self.stack.resize(base + code.locals.len(), UNBOUND);
                        if long > 0
                            && let Err(error) = self.made(long)
                        {
                            self.stack.truncate(at);
                            return Err(error);
                        }
                        self.push_frame(Frame {
                            code,
                            pc: 0,
                            start: at as u32,
                            base: base as u32,
                            space,
                            names: None,
                            ret,
                            outer: None,
                        })?;
                        return Ok(Next::Frame);
                    }
                    let args = self.args_from(at, names);
                    self.stack.truncate(at);
                    return self.enter(id, args, ret);
                }
                Some(HeapObj::BoundMethod { receiver, func })
                    if self.stack[at + 1].is_unbound() =>
                {
                    let (receiver, func) = (receiver.clone(), func.clone());
                    self.stack[at] = func;
                    self.stack[at + 1] = receiver;
                }
                Some(HeapObj::Class(class))
                    if !class.native
                        && class.has & (Has::NEW | Has::ABSTRACT) == 0
                        && self.stack[at + 1].is_unbound()
                        && class.meta == self.kind_id(crate::value::Kind::Type) =>
                {
                    let init = self.type_attr(id, "__init__");
                    let python = matches!(
                        init.as_ref().and_then(|f| self.heap.of(f)),
                        Some(HeapObj::Function(_))
                    );
                    if !python {
                        return self.call_rest(at, names, host);
                    }
                    let args = self.stack[at + 2..].to_vec();
                    let object = self.new_instance(id, &args)?;
                    if let (PyVal::Handle(object), Some(init)) = (object, init) {
                        ret = Ret::Init(object);
                        self.stack[at] = init;
                        self.stack[at + 1] = PyVal::Handle(object);
                    }
                }
                Some(HeapObj::Instance(obj)) if self.stack[at + 1].is_unbound() => {
                    let class = obj.class_id;
                    match self.type_attr(class, "__call__") {
                        Some(func) if matches!(self.heap.of(&func), Some(HeapObj::Function(_))) => {
                            self.stack[at] = func;
                            self.stack[at + 1] = PyVal::Handle(id);
                        }
                        _ => return self.call_rest(at, names, host),
                    }
                }
                _ => return self.call_rest(at, names, host),
            }
        }
    }

    /// Calls what is not a Python function.
    fn call_rest(&mut self, at: usize, names: Option<&[Name]>, host: Host) -> Res<Next> {
        let args = self.args_from(at, names);
        let callee = self.pop();
        let value = self.invoke(&callee, args, host)?;
        self.push(value);
        Ok(Next::Same)
    }

    #[inline(never)]
    fn spread_step(&mut self, host: Host) -> Res<Next> {
        let (named, list) = (self.pop(), self.pop());
        let mut pos = match self.heap.of(&list) {
            Some(HeapObj::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        self.consume_fuel(pos.len() as u64 / 16)?;
        let named = match self.heap.of(&named) {
            Some(HeapObj::Dict(entries)) => {
                let one = |(k, v): &(crate::value::PyKey, PyVal)| match k {
                    crate::value::PyKey::Str(k) => Some((Name::from(k.as_str()), v.clone())),
                    _ => None,
                };
                entries.iter().filter_map(one).collect()
            }
            _ => Vec::new(),
        };
        let receiver = self.pop();
        if !receiver.is_unbound() {
            pos.insert(0, receiver);
        }
        let callee = self.pop();
        if let PyVal::Handle(id) = callee
            && matches!(self.heap.get(id), Some(HeapObj::Function(_)))
        {
            return self.enter(id, Args { pos, named }, Ret::Push);
        }
        let value = self.invoke(&callee, Args { pos, named }, host)?;
        self.push(value);
        Ok(Next::Same)
    }

    pub(crate) fn not_callable(&self, value: &PyVal) -> PyError {
        let of = self.type_name(value);
        self.type_err(format!("'{of}' object is not callable"))
    }

    /// Makes the frame of a function, or the generator that it gives, which goes on the stack.
    fn enter(&mut self, id: ObjId, args: Args, ret: Ret) -> Res<Next> {
        let Some(HeapObj::Function(f)) = self.heap.get(id) else {
            return Err(self.type_err("a function is needed"));
        };
        let (code, space) = (Arc::clone(&f.code), f.space);
        let cells: Vec<PyVal> = f.cells.iter().map(|c| PyVal::Handle(*c)).collect();
        let func = PyFunc::clone(f);
        let mut values = self.bind(&func, args)?;
        values.extend(cells);
        values.resize(code.locals.len(), UNBOUND);
        let start = self.stack.len() as u32;
        let frame = Frame {
            code: Arc::clone(&code),
            pc: 0,
            start,
            base: start,
            space,
            names: None,
            ret,
            outer: None,
        };
        if code.generator {
            let made = HeapObj::Generator(PyGen {
                name: (*code.name).clone(),
                state: GenState::Waiting {
                    frame: Box::new(frame),
                    values,
                    started: false,
                },
                handled: None,
            });
            let made = self.new_obj(made)?;
            self.push(made);
            return Ok(Next::Same);
        }
        self.stack.append(&mut values);
        self.push_frame(frame)?;
        Ok(Next::Frame)
    }

    /// The variables that the parameters become.
    fn bind(&mut self, f: &PyFunc, args: Args) -> Res<Vec<PyVal>> {
        let params = &f.params;
        let count = params.positional.len();
        let Args { mut pos, named } = args;
        let given = pos.len();
        let rest = match given > count {
            true => pos.split_off(count),
            false => Vec::new(),
        };
        let mut values = pos;
        values.resize(params.count().max(count), UNBOUND);
        let mut others = Vec::new();
        let mut wrong = Vec::new();
        for (name, value) in named {
            let same = |n: &Name| Arc::ptr_eq(n, &name) || **n == *name;
            let at = params.positional.iter().position(same);
            let at = match at {
                Some(at) if at < params.only_positional => {
                    if params.kwarg.is_none() {
                        wrong.push(name);
                        continue;
                    }
                    None
                }
                Some(at) => Some(at),
                None => params.only_named.iter().position(same).map(|at| count + at),
            };
            match at {
                Some(at) if !values[at].is_unbound() => {
                    let of = f.qualname();
                    let why = format!("{of}() got multiple values for argument '{name}'");
                    return Err(self.type_err(why));
                }
                Some(at) => values[at] = value,
                None if params.kwarg.is_some() => others.push((name, value)),
                None => return Err(self.unexpected(f, &name)),
            }
        }
        if !wrong.is_empty() {
            let why = format!(
                "{}() got some positional-only arguments passed as keyword arguments: '{}'",
                f.qualname(),
                wrong.iter().map(|n| &**n).collect::<Vec<_>>().join(", ")
            );
            return Err(self.type_err(why));
        }
        if !rest.is_empty() && params.vararg.is_none() {
            let only = params.only_named.len();
            let named = values[count..count + only]
                .iter()
                .filter(|v| !v.is_unbound())
                .count();
            return Err(self.too_many(f, given, named));
        }
        let first = count - f.defaults.len();
        for at in first..count {
            if values[at].is_unbound() {
                values[at] = self.copied(f.defaults[at - first].clone())?;
            }
        }
        let missing = |from: &[PyVal], names: &[Name]| -> Vec<Name> {
            let all = from.iter().zip(names).filter(|(v, _)| v.is_unbound());
            all.map(|(_, n)| n.clone()).collect()
        };
        let gone = missing(&values[..count], &params.positional);
        if !gone.is_empty() {
            return Err(self.missing(f, "positional", &gone));
        }
        for (at, value) in f.named_defaults.iter().enumerate() {
            if values[count + at].is_unbound() {
                values[count + at] = self.copied(value.clone())?;
            }
        }
        let gone = missing(
            &values[count..count + params.only_named.len()],
            &params.only_named,
        );
        if !gone.is_empty() {
            return Err(self.missing(f, "keyword-only", &gone));
        }
        let mut at = count + params.only_named.len();
        if params.vararg.is_some() {
            values[at] = self.new_tuple(rest)?;
            at += 1;
        }
        if params.kwarg.is_some() {
            let key = |(k, v): (Name, PyVal)| (crate::value::PyKey::Str(k.to_string()), v);
            values[at] = self.new_dict(others.into_iter().map(key).collect())?;
        }
        Ok(values)
    }

    fn unexpected(&self, f: &PyFunc, name: &str) -> PyError {
        let known = f.params.positional.iter().skip(f.params.only_positional);
        let known: Vec<&str> = known.chain(&f.params.only_named).map(|n| &**n).collect();
        let near = crate::object::nearest(name, &known);
        let near = near.map_or(String::new(), |n| format!(". Did you mean '{n}'?"));
        let of = f.qualname();
        self.type_err(format!(
            "{of}() got an unexpected keyword argument '{name}'{near}"
        ))
    }

    fn missing(&self, f: &PyFunc, what: &str, names: &[Name]) -> PyError {
        let quoted: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
        let list = match &quoted[..] {
            [one] => one.clone(),
            [a, b] => format!("{a} and {b}"),
            [first @ .., last] => format!("{}, and {last}", first.join(", ")),
            [] => String::new(),
        };
        let s = if names.len() == 1 { "" } else { "s" };
        let (of, count) = (f.qualname(), names.len());
        self.type_err(format!(
            "{of}() missing {count} required {what} argument{s}: {list}"
        ))
    }

    fn too_many(&self, f: &PyFunc, given: usize, named: usize) -> PyError {
        let most = f.params.positional.len();
        let least = most - f.defaults.len();
        let takes = match least == most {
            true => format!("{most}"),
            false => format!("from {least} to {most}"),
        };
        let s = if most == 1 && least == most { "" } else { "s" };
        let was = if given == 1 && named == 0 {
            "was"
        } else {
            "were"
        };
        let of = f.qualname();
        let given = match named {
            0 => format!("{given}"),
            n => {
                let more = if given == 1 { "" } else { "s" };
                let only = if n == 1 { "" } else { "s" };
                format!("{given} positional argument{more} (and {n} keyword-only argument{only})")
            }
        };
        let why = format!("{of}() takes {takes} positional argument{s} but {given} {was} given");
        self.type_err(why)
    }

    /// Calls anything.
    pub(crate) fn invoke(&mut self, callee: &PyVal, args: Args, host: Host) -> Res {
        self.nested(|vm| vm.invoke_nested(callee, args, host))
    }

    /// Does something that can come back to itself through the interpreter alone, without a
    /// function in Python that would count: `A.__init__ = A`.
    pub(crate) fn nested<T>(&mut self, work: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        self.nested_by(1, work)
    }

    /// The same for what needs as much of the stack as `levels` of these.
    pub(crate) fn nested_by<T>(
        &mut self,
        levels: usize,
        work: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        if self.nested + levels > MAX_NESTED {
            return Err(self.too_deep());
        }
        self.nested += levels;
        let result = work(self);
        self.nested -= levels;
        result
    }

    #[cold]
    pub(crate) fn too_deep(&self) -> PyError {
        self.runtime_err("RecursionError", "maximum recursion depth exceeded")
    }

    fn invoke_nested(&mut self, callee: &PyVal, mut args: Args, mut host: Host) -> Res {
        let mut callee = callee.clone();
        for hop in 0..MAX_CALL_DEPTH as u64 {
            let PyVal::Handle(id) = callee else {
                return Err(self.not_callable(&callee));
            };
            // What only stands for something else that is called.
            callee = match self.heap.get(id) {
                Some(HeapObj::BoundMethod { receiver, func }) => {
                    args.pos.insert(0, receiver.clone());
                    func.clone()
                }
                Some(HeapObj::Alias(alias)) if !alias.union => alias.origin.clone(),
                Some(HeapObj::StaticMethod(func)) => func.clone(),
                Some(HeapObj::Instance(obj)) => {
                    let class = obj.class_id;
                    match self.type_attr(class, "__call__") {
                        Some(func) => self.bound(func, &callee, class, host.as_deref_mut())?,
                        None => return Err(self.not_callable(&callee)),
                    }
                }
                _ => return self.invoke_plain(id, args, host),
            };
            self.consume_fuel(hop / 4)?;
        }
        Err(self.too_deep())
    }

    fn invoke_plain(&mut self, id: ObjId, mut args: Args, host: Host) -> Res {
        match self.heap.get(id) {
            Some(HeapObj::Function(_)) => match self.enter(id, args, Ret::Out)? {
                Next::Frame => self.run_nested(host),
                Next::Same => Ok(self.pop()),
            },
            Some(HeapObj::Builtin(native)) => {
                let native = *native;
                self.call_native(native, args, host)
            }
            Some(HeapObj::BoundBuiltin { receiver, native }) => {
                let native = *native;
                args.pos.insert(0, receiver.clone());
                self.call_native(native, args, host)
            }
            Some(HeapObj::NativeFn(name)) => {
                let name = name.clone();
                self.call_game(None, &name, args, host)
            }
            Some(HeapObj::BoundNativeMethod { receiver, method }) => {
                let (receiver, method) = (receiver.clone(), method.clone());
                self.call_game(Some(receiver), &method, args, host)
            }
            Some(HeapObj::Class(_)) => self.construct(id, args, host),
            Some(HeapObj::Native(crate::value::NativeObjKind::Decorator(decorator))) => {
                let decorator = decorator.clone();
                crate::bindings::apply_decorator(self, *decorator, args.pos, host)
            }
            _ => Err(self.not_callable(&PyVal::Handle(id))),
        }
    }

    // The other steps

    #[inline(never)]
    fn other_step(&mut self, op: Op, code: &Arc<Code>, base: usize, host: Host) -> Res<()> {
        match op {
            Op::Big(at) => {
                let value = self.new_obj(HeapObj::BigInt(code.bigs[at as usize].clone()))?;
                self.push(value);
            }
            Op::Ellipsis => self.push(self.ellipsis.clone()),
            Op::Dup | Op::Over(_) => {
                let below = if let Op::Over(n) = op { n as usize } else { 0 };
                let value = self.stack[self.stack.len() - 1 - below].clone();
                let value = self.copied(value)?;
                self.push(value);
            }
            Op::Dup2 => {
                let from = self.stack.len() - 2;
                for at in from..from + 2 {
                    let value = self.stack[at].clone();
                    let value = self.copied(value)?;
                    self.push(value);
                }
            }
            Op::Swap => {
                let len = self.stack.len();
                self.stack.swap(len - 1, len - 2);
            }
            Op::Rot3 => {
                let from = self.stack.len() - 3;
                self.stack[from..].rotate_right(1);
            }
            Op::LoadTemp(at) => {
                let value = self.stack[base + code.locals.len() + at as usize].clone();
                self.push(value);
            }
            Op::Truncate(depth) => {
                self.stack
                    .truncate(base + code.locals.len() + depth as usize);
            }
            Op::DeleteFast(slot) => {
                let at = base + slot as usize;
                if self.stack[at].is_unbound() {
                    return Err(self.unbound(code, slot));
                }
                self.stack[at] = UNBOUND;
            }
            Op::MakeCell(slot) => {
                let at = base + slot as usize;
                let value = std::mem::replace(&mut self.stack[at], UNBOUND);
                self.stack[at] = self.new_obj(HeapObj::Cell(value))?;
            }
            Op::NewCell(slot) => {
                let cell = self.new_obj(HeapObj::Cell(UNBOUND))?;
                self.stack[base + slot as usize] = cell;
            }
            Op::LoadCell(slot) => self.push(self.stack[base + slot as usize].clone()),
            Op::StoreDeref(slot) => {
                let value = self.pop();
                self.set_cell(base + slot as usize, value)?;
            }
            Op::DeleteDeref(slot) => {
                let at = base + slot as usize;
                if self.cell(at).is_none() {
                    return Err(self.unbound(code, slot));
                }
                self.set_cell(at, UNBOUND)?;
            }
            Op::DeleteGlobal(at) => {
                let space = self.frames.last().map_or(0, |f| f.space);
                let globals = self.space_mut(space);
                let old = std::mem::replace(&mut globals.values[at as usize], UNBOUND);
                if old.is_unbound() {
                    return Err(self.no_name(self.space(space).name(at)));
                }
            }
            Op::LoadName(..)
            | Op::LoadNameDeref(..)
            | Op::StoreName(_)
            | Op::DeleteName(_)
            | Op::Annotate(_) => self.class_step(op, code, base)?,
            Op::StoreAttr(at) => {
                let object = self.pop();
                let value = self.pop();
                self.set_attr(&object, &code.names[at as usize], value, host)?;
            }
            Op::DeleteAttr(at) => {
                let object = self.pop();
                self.del_attr(&object, &code.names[at as usize], host)?;
            }
            Op::SetItem => {
                let index = self.pop();
                let object = self.pop();
                let value = self.pop();
                self.set_item(&object, index, value, host)?;
            }
            Op::DelItem => {
                let index = self.pop();
                let object = self.pop();
                self.del_item(&object, &index, host)?;
            }
            Op::GetSlice | Op::SetSlice | Op::DelSlice | Op::BuildSlice => {
                self.slice_step(op, host)?;
            }
            Op::Unary(op) => {
                let value = self.pop();
                let value = self.unary(op, value, host)?;
                self.push(value);
            }
            Op::GetIter => {
                let value = self.pop();
                let it = self.iter(value, host)?;
                self.push(it);
            }
            Op::BuildList(count) => {
                let items = self.pop_many(count as usize);
                let list = self.new_list(items)?;
                self.push(list);
            }
            Op::BuildTuple(count) => {
                let items = self.pop_many(count as usize);
                let tuple = self.new_tuple(items)?;
                self.push(tuple);
            }
            Op::ListToTuple => {
                let list = self.pop();
                let items = self.to_vec(&list)?;
                let tuple = self.new_tuple(items)?;
                self.push(tuple);
            }
            Op::BuildSet(_)
            | Op::BuildDict(_)
            | Op::ListAppend(_)
            | Op::SetAdd(_)
            | Op::DictAdd(_)
            | Op::ListExtend
            | Op::ArgsExtend
            | Op::SetExtend
            | Op::DictExtend
            | Op::SpreadNamed => self.build_step(op, host)?,
            Op::BuildText(count) => {
                let parts = self.pop_many(count as usize);
                let mut text = String::with_capacity(parts.iter().map(weight_of).sum());
                parts
                    .iter()
                    .filter_map(PyVal::as_str)
                    .for_each(|p| text.push_str(p));
                let text = self.new_text(text)?;
                self.push(text);
            }
            Op::Format(b'b', false) => {
                let text = self.pop();
                let bytes = text.as_str().unwrap_or("").chars().map(|c| c as u32 as u8);
                let bytes = self.new_obj(HeapObj::Bytes(bytes.collect()))?;
                self.push(bytes);
            }
            Op::Format(conversion, has_spec) => {
                let spec = if has_spec {
                    self.pop()
                } else {
                    PyVal::Str(String::new())
                };
                let value = self.pop();
                let conversion = (conversion != 0).then(|| char::from(conversion));
                let spec = spec.as_str().unwrap_or("");
                let text = self.formatted(value, conversion, spec, host)?;
                let text = self.new_text(text)?;
                self.push(text);
            }
            Op::MakeFunction(at) => self.make_function(&code.codes[at as usize])?,
            Op::BuildClass(at) => {
                let named = self.pop();
                let bases = self.pop();
                let body = self.pop();
                let name = code.names[at as usize].clone();
                let class = self.build_class(name, body, bases, named, host)?;
                self.push(class);
            }
            Op::Raise(_)
            | Op::Reraise
            | Op::PushExc
            | Op::PopExc
            | Op::RestoreExc(_)
            | Op::MatchExc
            | Op::AssertFail(_)
            | Op::AssertCompared(_) => self.exc_step(op, code, base, host)?,
            Op::WithEnter => {
                let manager = self.pop();
                self.enter_with(&manager, host)?;
            }
            Op::WithExcept => {
                let len = self.stack.len();
                let (exit, exc) = (self.stack[len - 3].clone(), self.stack[len - 1].clone());
                let class = PyVal::Handle(self.class_of(&exc));
                self.stack.extend([exit, UNBOUND, class, exc, PyVal::None]);
            }
            Op::UnpackSeq(count) => self.unpack(count as usize, host)?,
            Op::UnpackStar(before, after) => {
                self.unpack_star(before.into(), after.into(), host)?;
            }
            Op::Import(at) => {
                let module = self.import(&code.names[at as usize], host)?;
                self.push(module);
            }
            Op::ImportFrom(at) => {
                let module = self.stack.last().cloned().unwrap_or(PyVal::None);
                let value = self.import_from(&module, &code.names[at as usize], host)?;
                self.push(value);
            }
            Op::ImportStar => {
                let module = self.pop();
                self.import_star(&module)?;
            }
            Op::MatchSeq(..)
            | Op::MatchMap
            | Op::MatchKeys
            | Op::MatchClass(..)
            | Op::MatchRest => {
                self.match_step(op, code, host)?;
            }
            _ => return Err(self.runtime_err("SystemError", format!("unknown step {op:?}"))),
        }
        Ok(())
    }

    fn set_cell(&mut self, at: usize, value: PyVal) -> Res<()> {
        let bytes = weight_of(&value);
        let PyVal::Handle(id) = self.stack[at] else {
            return Ok(());
        };
        if let Some(HeapObj::Cell(place)) = self.heap.get_mut(id) {
            let old = std::mem::replace(place, value);
            self.heap.shrink(weight_of(&old));
            self.grow(bytes)?;
        }
        Ok(())
    }

    /// The names in the body of a class.
    fn class_step(&mut self, op: Op, code: &Code, base: usize) -> Res<()> {
        let frame = self.frames.last();
        let (names, space) = frame.map_or((None, 0), |f| (f.names, f.space));
        let Some(names) = names else {
            return Err(self.runtime_err("SystemError", "no class body"));
        };
        match op {
            Op::LoadName(name, _) | Op::LoadNameDeref(name, _) => {
                let name = &code.names[name as usize];
                if let Some(HeapObj::Names(all)) = self.heap.get(names)
                    && let Some(value) = all.get(name)
                {
                    let value = value.clone();
                    self.push(value);
                    return Ok(());
                }
                let value = match op {
                    Op::LoadNameDeref(_, slot) => self.cell(base + slot as usize).cloned(),
                    Op::LoadName(_, at) => {
                        let globals = self.space(space);
                        let all = [&globals.values[at as usize], &globals.builtins[at as usize]];
                        all.into_iter().find(|v| !v.is_unbound()).cloned()
                    }
                    _ => None,
                };
                let value = value.ok_or_else(|| self.no_name(name))?;
                self.push(value);
            }
            Op::StoreName(name) => {
                let value = self.pop();
                let name = &code.names[name as usize];
                self.grow(24 + name.len() + value.approx_size())?;
                if let Some(HeapObj::Names(all)) = self.heap.get_mut(names) {
                    all.set(name, value);
                }
            }
            Op::DeleteName(name) => {
                let name = &code.names[name as usize];
                let Some(HeapObj::Names(all)) = self.heap.get_mut(names) else {
                    return Ok(());
                };
                if all.remove(name).is_none() {
                    return Err(self.no_name(name));
                }
            }
            Op::Annotate(name) => {
                let text = self.pop();
                let name = &code.names[name as usize];
                let found = match self.heap.get(names) {
                    Some(HeapObj::Names(all)) => all.get("__annotations__").cloned(),
                    _ => None,
                };
                let dict = match found {
                    Some(dict) => dict,
                    None => {
                        let dict = self.new_dict(Vec::new())?;
                        if let Some(HeapObj::Names(all)) = self.heap.get_mut(names) {
                            all.put("__annotations__", dict.clone());
                        }
                        dict
                    }
                };
                self.set_item(&dict, PyVal::text(&**name), text, None)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn make_function(&mut self, code: &Arc<Code>) -> Res<()> {
        let cells = self.pop();
        let named_defaults = self.pop();
        let defaults = self.pop();
        let items = |v: PyVal| match v {
            PyVal::Tuple(items) => items.into_vec(),
            _ => Vec::new(),
        };
        let cells = items(cells).into_iter().filter_map(|c| match c {
            PyVal::Handle(id) => Some(id),
            _ => None,
        });
        let func = PyFunc {
            name: code.name.to_string(),
            file: Arc::clone(&code.file),
            params: Arc::clone(&code.params),
            line: code.line,
            code: Arc::clone(code),
            defaults: items(defaults),
            named_defaults: items(named_defaults),
            cells: cells.collect(),
            space: self.frames.last().map_or(0, |f| f.space),
            attrs: Attrs::default(),
        };
        let func = self.new_obj(HeapObj::Function(Box::new(func)))?;
        self.push(func);
        Ok(())
    }

    fn exc_step(&mut self, op: Op, code: &Code, base: usize, host: Host) -> Res<()> {
        match op {
            Op::PushExc => {
                let exc = self.pop();
                let before = self.active_exc.replace(exc.clone());
                self.push(before.unwrap_or(PyVal::None));
                self.push(exc);
            }
            Op::PopExc => {
                let before = self.pop();
                self.active_exc = Some(before).filter(|v| !v.is_none());
            }
            Op::RestoreExc(depth) => {
                let before = &self.stack[base + code.locals.len() + depth as usize];
                self.active_exc = Some(before.clone()).filter(|v| !v.is_none());
            }
            Op::Reraise => {
                let exc = self.pop();
                let before = self.pop();
                self.active_exc = Some(before).filter(|v| !v.is_none());
                return Err(self.error_of(&exc));
            }
            Op::MatchExc => {
                let class = self.pop();
                let exc = self.stack.last().cloned().unwrap_or(PyVal::None);
                let found = self.catches(&exc, &class)?;
                self.push(PyVal::Bool(found));
            }
            Op::AssertFail(message) => {
                let args = match message {
                    true => vec![self.pop()],
                    false => Vec::new(),
                };
                return Err(self.err_with("AssertionError", args));
            }
            Op::AssertCompared(sign) => {
                let (b, a) = (self.pop(), self.pop());
                let shown = |v: &PyVal| {
                    let text = self.val_to_repr(v);
                    text.chars().take(200).collect::<String>()
                };
                let (a, b) = (shown(&a), shown(&b));
                self.failed_assert = format!("assertion failed: {a} {} {b}", sign.sign());
                return Err(self.err_with("AssertionError", Vec::new()));
            }
            Op::Raise(count) => {
                let cause = (count > 1).then(|| self.pop());
                let exc = (count > 0).then(|| self.pop());
                return Err(self.raise(exc, cause, host)?);
            }
            _ => {}
        }
        Ok(())
    }

    /// An error with this exception object.
    pub(crate) fn error_of(&self, value: &PyVal) -> PyError {
        let class = self.class_of(value);
        let frames = match self.heap.of(value) {
            Some(HeapObj::Instance(obj)) => match &obj.inner {
                Inner::Exc(exc) => exc.frames.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        PyError::Runtime {
            kind: self.class_name(class),
            message: String::new(),
            frames,
            value: Raised(Some(value.clone())),
        }
    }
}

fn weight_of(value: &PyVal) -> usize {
    weight(std::slice::from_ref(value))
}
