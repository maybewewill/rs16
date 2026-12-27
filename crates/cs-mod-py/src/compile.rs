//! Makes the steps for [`crate::run`] of the tree that the parser gives.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ast::{
    BoolOp, CallArg, CmpOp, Comprehension, ExceptHandler, Expr, ExprKind, FStringPart, MatchCase,
    Params as AstParams, Pattern, Program, Stmt, StmtKind, Target, UnaryOp,
};
use crate::code::{Code, Globals, Guard, Name2, Op, Params};
use crate::error::PyError;
use crate::scope::{Place, ScopeKind, Scopes, address, find_scopes, mangled};
use crate::value::{Name, PyVal};

/// The most steps of one function: a `finally` is there once for every way out of its `try`.
const MOST_OPS: usize = 200_000;

type Made<T = ()> = Result<T, PyError>;

/// Something that has to be left in order when a `return`, `break` or `continue` goes out of it.
#[derive(Clone)]
enum Block<'t> {
    /// `depth` is that of the stack in the loop, `outside` after it.
    Loop {
        top: usize,
        end: usize,
        depth: u32,
        outside: u32,
    },
    /// The part of a `try` that has a guard, which starts at `from`.
    Try {
        target: usize,
        depth: u32,
        from: u32,
    },
    /// What a `finally` does.
    Finally(&'t [Stmt]),
    /// In a handler: the exception before is at `depth`, and the name goes away at the end.
    Handler { depth: u32, name: Option<&'t str> },
    /// In a `with`: its exit function is at `depth`.
    With { depth: u32 },
}

#[derive(PartialEq, Eq, Hash)]
enum ConstKey {
    Int(i64),
    Float(u64),
    Str(String),
}

/// A code that is being made.
struct Unit<'t> {
    scope: usize,
    code: Code,
    depth: u32,
    blocks: Vec<Block<'t>>,
    /// Where each label is.
    labels: Vec<u32>,
    consts: HashMap<ConstKey, u32>,
    names: HashMap<String, u32>,
    /// The places of the variables, by the scope they are of.
    slots: HashMap<(usize, String), u32>,
}

struct Compiler<'t, 'g> {
    file: Name,
    scopes: Scopes,
    globals: &'g mut Globals,
    texts: HashMap<String, Name>,
    units: Vec<Unit<'t>>,
    /// The scope the code is in, which may be a comprehension of the last unit.
    at: usize,
    line: usize,
}

/// `typed`: the value of the last line is what the code gives.
pub fn compile(
    file: &Arc<str>,
    program: &Program,
    globals: &mut Globals,
    typed: bool,
) -> Made<Arc<Code>> {
    let mut compiler = Compiler {
        file: file.clone(),
        scopes: find_scopes(file, program)?,
        globals,
        texts: HashMap::new(),
        units: Vec::new(),
        at: 0,
        line: 1,
    };
    compiler.open(0, "<module>", "<module>");
    let mut body = &program.body[..];
    if typed
        && let Some((
            Stmt {
                kind: StmtKind::Expr(value),
                ..
            },
            before,
        )) = body.split_last()
    {
        body = before;
        compiler.body(body)?;
        compiler.expr(value)?;
        compiler.emit(Op::Return);
        return compiler.close();
    }
    if !typed {
        compiler.unit().code.doc = doc(body);
    }
    compiler.body(body)?;
    compiler.emit(Op::None);
    compiler.emit(Op::Return);
    compiler.close()
}

/// The text in the first line.
fn doc(body: &[Stmt]) -> Option<String> {
    match &body.first()?.kind {
        StmtKind::Expr(Expr {
            kind: ExprKind::Str(text),
            ..
        }) => Some(clean_doc(text)),
        _ => None,
    }
}

/// A text over several lines without the indentation of the code.
fn clean_doc(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().trim_start().to_string();
    let rest: Vec<&str> = lines.collect();
    let indent = |line: &&str| line.len() - line.trim_start().len();
    let least = rest
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or(0);
    let mut out = first;
    for line in rest {
        out.push('\n');
        out.push_str(line.get(least..).unwrap_or(line.trim_start()));
    }
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

impl<'t> Unit<'t> {
    fn new(scope: usize) -> Self {
        Self {
            scope,
            code: Code::default(),
            depth: 0,
            blocks: Vec::new(),
            labels: Vec::new(),
            consts: HashMap::new(),
            names: HashMap::new(),
            slots: HashMap::new(),
        }
    }

    fn slot(&mut self, scope: usize, name: &str, text: Name) -> u32 {
        let next = self.code.locals.len() as u32;
        let slot = *self.slots.entry((scope, name.to_string())).or_insert(next);
        if slot == next {
            self.code.locals.push(text);
        }
        slot
    }
}

/// The parts of `a == b` and the like, not of `a < b < c`.
fn one_comparison(test: &Expr) -> Option<(&Expr, CmpOp, &Expr)> {
    match &test.kind {
        ExprKind::Compare {
            left,
            ops,
            comparators,
        } if ops.len() == 1 => Some((left, ops[0], comparators.first()?)),
        _ => None,
    }
}

/// How the depth of the stack changes when the step goes on with the next one.
fn effect(op: Op) -> i32 {
    match op {
        Op::Const(_) | Op::Big(_) | Op::None | Op::Bool(_) | Op::Ellipsis => 1,
        Op::Dup | Op::Over(_) | Op::Nothing => 1,
        Op::Pop | Op::DeleteAttr(_) | Op::Annotate(_) => -1,
        Op::Dup2 => 2,
        Op::Swap | Op::Rot3 | Op::JumpBack(_) | Op::Jump(_) => 0,
        Op::LoadFast(_) | Op::LoadCell(_) | Op::LoadDeref(_) | Op::LoadGlobal(_) => 1,
        Op::LoadName(..) | Op::LoadNameDeref(..) => 1,
        Op::StoreFast(_) | Op::StoreDeref(_) | Op::StoreGlobal(_) | Op::StoreName(_) => -1,
        Op::DeleteFast(_) | Op::DeleteDeref(_) | Op::DeleteGlobal(_) | Op::DeleteName(_) => 0,
        Op::MakeCell(_) | Op::NewCell(_) => 0,
        Op::LoadAttr(_) | Op::Unary(_) | Op::GetIter | Op::ListToTuple => 0,
        Op::StoreAttr(_) | Op::DelItem => -2,
        Op::LoadMethod(_) => 1,
        Op::GetItem | Op::Binary(_) | Op::InPlace(_) | Op::Compare(_) => -1,
        Op::SetItem => -3,
        Op::GetSlice => -3,
        Op::SetSlice => -5,
        Op::DelSlice => -4,
        Op::BuildSlice => -2,
        Op::JumpIfFalse(_) | Op::JumpIfTrue(_) | Op::JumpIfNone(_) => -1,
        Op::JumpIfFalseOrPop(_) | Op::JumpIfTrueOrPop(_) => -1,
        Op::ForIter(_) => 1,
        Op::BuildList(n) | Op::BuildTuple(n) | Op::BuildSet(n) | Op::BuildText(n) => 1 - n as i32,
        Op::BuildDict(n) => 1 - 2 * n as i32,
        Op::ListAppend(_) | Op::SetAdd(_) => -1,
        Op::DictAdd(_) => -2,
        Op::ListExtend | Op::ArgsExtend | Op::SetExtend | Op::DictExtend | Op::SpreadNamed => -1,
        Op::Format(_, spec) => -i32::from(spec),
        Op::Call(n) | Op::CallNamed(_, n) => -(n as i32) - 1,
        Op::CallSpread => -3,
        Op::MakeFunction(_) | Op::BuildClass(_) => -2,
        Op::Return => -1,
        Op::Yield | Op::Send(_) => 0,
        Op::Raise(n) => -i32::from(n),
        Op::Reraise => -2,
        Op::PushExc | Op::WithEnter => 1,
        Op::PopExc => -1,
        Op::MatchExc => 0,
        Op::AssertFail(message) => -i32::from(message),
        Op::AssertCompared(_) => -2,
        Op::WithExcept => 5,
        Op::UnpackSeq(n) => n as i32 - 1,
        Op::UnpackStar(a, b) => i32::from(a) + i32::from(b),
        Op::Import(_) | Op::ImportFrom(_) => 1,
        Op::ImportStar => -1,
        Op::MatchSeq(..) | Op::MatchMap => 0,
        Op::MatchKeys | Op::MatchClass(..) | Op::MatchRest => -1,
        Op::LoadTemp(_) => 1,
        Op::RestoreExc(_) | Op::Truncate(_) => 0,
    }
}

impl<'t> Compiler<'t, '_> {
    fn err<T>(&self, msg: impl Into<String>) -> Made<T> {
        Err(PyError::syntax(&*self.file, self.line, 1, msg))
    }

    fn unit(&mut self) -> &mut Unit<'t> {
        self.units.last_mut().expect("there is always the file")
    }

    fn text(&mut self, text: &str) -> Name {
        if let Some(name) = self.texts.get(text) {
            return name.clone();
        }
        let name = Name::from(text);
        self.texts.insert(text.to_string(), name.clone());
        name
    }

    /// The name as the class around it makes it.
    fn own(&self, name: &str) -> String {
        let class = self.scopes.all[self.at].class.as_deref();
        mangled(class, name).unwrap_or_else(|| name.to_string())
    }

    fn open(&mut self, scope: usize, name: &str, qualname: &str) {
        let mut unit = Unit::new(scope);
        unit.code.name = Name2(self.text(name));
        unit.code.qualname = Name2(self.text(qualname));
        unit.code.file = Name2(self.file.clone());
        unit.code.line = self.line;
        unit.code.generator = self.scopes.all[scope].generator;
        unit.code.is_class = self.scopes.all[scope].kind == ScopeKind::Class;
        self.units.push(unit);
        self.at = scope;
    }

    fn close(&mut self) -> Made<Arc<Code>> {
        let Some(unit) = self.units.pop() else {
            return self.err("nothing to compile");
        };
        let mut code = unit.code;
        let at = |label: u32| unit.labels[label as usize];
        for op in &mut code.ops {
            match op {
                Op::Jump(to)
                | Op::JumpBack(to)
                | Op::JumpIfFalse(to)
                | Op::JumpIfTrue(to)
                | Op::JumpIfFalseOrPop(to)
                | Op::JumpIfTrueOrPop(to)
                | Op::JumpIfNone(to)
                | Op::ForIter(to)
                | Op::Send(to) => *to = at(*to),
                _ => {}
            }
        }
        for guard in &mut code.guards {
            guard.target = at(guard.target);
        }
        if let Some(around) = self.units.last() {
            self.at = around.scope;
        }
        Ok(Arc::new(code))
    }

    fn emit(&mut self, op: Op) {
        let line = self.line as u32;
        let unit = self.unit();
        unit.depth = unit.depth.saturating_add_signed(effect(op));
        unit.code.ops.push(op);
        unit.code.lines.push(line);
    }

    fn here(&mut self) -> u32 {
        self.unit().code.ops.len() as u32
    }

    fn depth(&mut self) -> u32 {
        self.unit().depth
    }

    fn label(&mut self) -> usize {
        let unit = self.unit();
        unit.labels.push(u32::MAX);
        unit.labels.len() - 1
    }

    fn put(&mut self, label: usize) {
        let here = self.here();
        self.unit().labels[label] = here;
    }

    /// The same where only jumps lead to, with so many values on the stack.
    fn put_at(&mut self, label: usize, depth: u32) {
        self.put(label);
        self.unit().depth = depth;
    }

    fn jump(&mut self, op: fn(u32) -> Op, label: usize) {
        self.emit(op(label as u32));
    }

    fn name(&mut self, name: &str) -> u32 {
        if let Some(at) = self.unit().names.get(name) {
            return *at;
        }
        let text = self.text(name);
        let unit = self.unit();
        let at = unit.code.names.len() as u32;
        unit.code.names.push(text);
        unit.names.insert(name.to_string(), at);
        at
    }

    fn constant(&mut self, value: PyVal) {
        let key = match &value {
            PyVal::None => return self.emit(Op::None),
            PyVal::Bool(b) => return self.emit(Op::Bool(*b)),
            PyVal::Int(n) => ConstKey::Int(*n),
            PyVal::Float(x) => ConstKey::Float(x.to_bits()),
            PyVal::Str(text) => ConstKey::Str(text.clone()),
            _ => return self.new_constant(value),
        };
        let unit = self.unit();
        let next = unit.code.consts.len() as u32;
        let at = *unit.consts.entry(key).or_insert(next);
        if at == next {
            unit.code.consts.push(value);
        }
        self.emit(Op::Const(at));
    }

    fn new_constant(&mut self, value: PyVal) {
        let unit = self.unit();
        unit.code.consts.push(value);
        let at = unit.code.consts.len() as u32 - 1;
        self.emit(Op::Const(at));
    }

    fn str(&mut self, text: &str) {
        self.constant(PyVal::Str(text.to_string()));
    }

    // Variables

    fn slot(&mut self, scope: usize, name: &str) -> u32 {
        let text = self.text(name);
        self.unit().slot(scope, name, text)
    }

    /// The place of a variable of a function further out.
    fn free_slot(&mut self, name: &str) -> u32 {
        let scope = self.unit().scope;
        self.slot(scope, name)
    }

    fn load(&mut self, name: &str) {
        let name = &self.own(name);
        match self.scopes.find(self.at, name) {
            Place::Own(scope) => {
                let slot = self.slot(scope, name);
                self.emit(Op::LoadFast(slot));
            }
            Place::Cell(scope) => {
                let slot = self.slot(scope, name);
                self.emit(Op::LoadDeref(slot));
            }
            Place::Free => {
                let slot = self.free_slot(name);
                self.emit(Op::LoadDeref(slot));
            }
            Place::Global => {
                let place = self.globals.place(name);
                self.emit(Op::LoadGlobal(place));
            }
            Place::Class => {
                let at = self.name(name) as u16;
                // A name that the class makes is before that one of the module.
                let here = &self.scopes.all[self.at];
                let made = here.syms.get(name).is_some_and(|s| s.bound);
                if !made && here.free.iter().any(|n| n == name) {
                    let slot = self.free_slot(name);
                    self.emit(Op::LoadNameDeref(at, slot));
                } else {
                    let place = self.globals.place(name);
                    self.emit(Op::LoadName(at, place));
                }
            }
        }
    }

    fn store(&mut self, name: &str) {
        self.store_in(self.at, name);
    }

    fn store_in(&mut self, scope: usize, name: &str) {
        let name = &self.own(name);
        let op = match self.scopes.find(scope, name) {
            Place::Own(scope) => Op::StoreFast(self.slot(scope, name)),
            Place::Cell(scope) => Op::StoreDeref(self.slot(scope, name)),
            Place::Free => Op::StoreDeref(self.free_slot(name)),
            Place::Global => Op::StoreGlobal(self.globals.place(name)),
            Place::Class => Op::StoreName(self.name(name)),
        };
        self.emit(op);
    }

    fn delete(&mut self, name: &str) {
        let name = &self.own(name);
        let op = match self.scopes.find(self.at, name) {
            Place::Own(scope) => Op::DeleteFast(self.slot(scope, name)),
            Place::Cell(scope) => Op::DeleteDeref(self.slot(scope, name)),
            Place::Free => Op::DeleteDeref(self.free_slot(name)),
            Place::Global => Op::DeleteGlobal(self.globals.place(name)),
            Place::Class => Op::DeleteName(self.name(name)),
        };
        self.emit(op);
    }

    /// The end of a handler takes its name away, also if the handler did so itself.
    fn clear(&mut self, name: &str) {
        self.emit(Op::None);
        self.store(name);
        self.delete(name);
    }

    /// A variable without a name.
    fn temp(&mut self) -> u32 {
        let text = self.text("");
        let unit = self.unit();
        unit.code.locals.push(text);
        unit.code.locals.len() as u32 - 1
    }

    // Statements

    fn body(&mut self, body: &'t [Stmt]) -> Made {
        body.iter().try_for_each(|stmt| self.stmt(stmt))
    }

    fn stmt(&mut self, stmt: &'t Stmt) -> Made {
        self.line = stmt.line;
        if self.unit().code.ops.len() > MOST_OPS {
            return self.err("this function is too large");
        }
        match &stmt.kind {
            StmtKind::Import(names) => {
                for (module, alias) in names {
                    let full = self.name(module);
                    self.emit(Op::Import(full));
                    match (alias, module.split_once('.')) {
                        (None, Some((top, _))) => {
                            self.emit(Op::Pop);
                            let at = self.name(top);
                            self.emit(Op::Import(at));
                            self.store(top);
                        }
                        (alias, _) => self.store(alias.as_deref().unwrap_or(module)),
                    }
                }
            }
            StmtKind::FromImport {
                module,
                names,
                star,
            } => self.import_from(module, names, *star)?,
            StmtKind::FuncDef {
                name,
                params,
                decorators,
                body,
            } => {
                decorators.iter().try_for_each(|d| self.decorator(d))?;
                self.function(address(stmt), name, params, |this| {
                    this.unit().code.doc = doc(body);
                    this.body(body)?;
                    this.emit(Op::None);
                    this.emit(Op::Return);
                    Ok(())
                })?;
                self.decorated(decorators);
                self.store(name);
            }
            StmtKind::ClassDef {
                name,
                args,
                decorators,
                body,
            } => {
                decorators.iter().try_for_each(|d| self.decorator(d))?;
                self.class(stmt, name, args, body)?;
                self.decorated(decorators);
                self.store(name);
            }
            StmtKind::Return(value) => self.returns(value.as_ref())?,
            StmtKind::Assign { targets, value } => {
                self.expr(value)?;
                for (i, target) in targets.iter().enumerate() {
                    if i + 1 < targets.len() {
                        self.emit(Op::Dup);
                    }
                    self.assign(target)?;
                }
            }
            StmtKind::Annotated {
                target,
                annotation,
                value,
            } => {
                if let Some(value) = value {
                    self.expr(value)?;
                    self.assign(target)?;
                }
                let in_class = self.scopes.all[self.at].kind == ScopeKind::Class;
                if let (Target::Name(name), true) = (target, in_class) {
                    self.str(annotation);
                    let name = self.own(name);
                    let at = self.name(&name);
                    self.emit(Op::Annotate(at));
                }
            }
            StmtKind::AugAssign { target, op, value } => match target {
                Target::Name(name) => {
                    self.load(name);
                    self.expr(value)?;
                    self.emit(Op::InPlace(*op));
                    self.store(name);
                }
                Target::Attr {
                    value: object,
                    attr,
                } => {
                    self.expr(object)?;
                    self.emit(Op::Dup);
                    let attr = self.own(attr);
                    let at = self.name(&attr);
                    self.emit(Op::LoadAttr(at));
                    self.expr(value)?;
                    self.emit(Op::InPlace(*op));
                    self.emit(Op::Swap);
                    self.emit(Op::StoreAttr(at));
                }
                Target::Subscript {
                    value: object,
                    index,
                } => {
                    self.expr(object)?;
                    self.expr(index)?;
                    self.emit(Op::Dup2);
                    self.emit(Op::GetItem);
                    self.expr(value)?;
                    self.emit(Op::InPlace(*op));
                    self.emit(Op::Rot3);
                    self.emit(Op::SetItem);
                }
                _ => return self.err("illegal expression for augmented assignment"),
            },
            StmtKind::If {
                test,
                body,
                elifs,
                orelse,
            } => {
                let end = self.label();
                self.branch(test, body, end)?;
                for (test, body) in elifs {
                    self.branch(test, body, end)?;
                }
                self.body(orelse)?;
                self.put(end);
            }
            StmtKind::While { test, body, orelse } => self.while_loop(test, body, orelse)?,
            StmtKind::For {
                target,
                iter,
                body,
                orelse,
            } => {
                self.expr(iter)?;
                self.emit(Op::GetIter);
                let (top, last, end) = (self.label(), self.label(), self.label());
                let depth = self.depth();
                self.put(top);
                self.jump(Op::ForIter, last);
                self.unit().blocks.push(Block::Loop {
                    top,
                    end,
                    depth,
                    outside: depth - 1,
                });
                self.assign(target)?;
                self.body(body)?;
                self.line = stmt.line;
                self.jump(Op::JumpBack, top);
                self.unit().blocks.pop();
                self.put_at(last, depth - 1);
                self.body(orelse)?;
                self.put(end);
            }
            StmtKind::Try {
                body,
                handlers,
                orelse,
                finalbody,
            } => self.try_statement(body, handlers, orelse, finalbody)?,
            StmtKind::With { items, body } => self.with(items, body)?,
            StmtKind::Match { subject, cases } => self.match_statement(subject, cases)?,
            StmtKind::Raise { exc, cause } => {
                let count = [exc, cause].into_iter().flatten().count() as u8;
                for value in [exc, cause].into_iter().flatten() {
                    self.expr(value)?;
                }
                self.line = stmt.line;
                self.emit(Op::Raise(count));
            }
            StmtKind::Assert { test, msg: None } if one_comparison(test).is_some() => {
                let Some((left, op, right)) = one_comparison(test) else {
                    return Ok(());
                };
                self.expr(left)?;
                self.expr(right)?;
                self.line = test.line;
                self.emit(Op::Dup2);
                self.emit(Op::Compare(op));
                let end = self.label();
                self.jump(Op::JumpIfTrue, end);
                let depth = self.depth();
                self.line = stmt.line;
                self.emit(Op::AssertCompared(op));
                self.put_at(end, depth);
                self.emit(Op::Pop);
                self.emit(Op::Pop);
            }
            StmtKind::Assert { test, msg } => {
                let end = self.label();
                self.expr(test)?;
                self.jump(Op::JumpIfTrue, end);
                let depth = self.depth();
                if let Some(msg) = msg {
                    self.expr(msg)?;
                }
                self.line = stmt.line;
                self.emit(Op::AssertFail(msg.is_some()));
                self.put_at(end, depth);
            }
            StmtKind::Delete(targets) => targets.iter().try_for_each(|t| self.delete_target(t))?,
            StmtKind::Break | StmtKind::Continue => {
                self.leave_loop(matches!(stmt.kind, StmtKind::Break))?;
            }
            StmtKind::Expr(value) => {
                let nothing = matches!(
                    value.kind,
                    ExprKind::Str(_) | ExprKind::Int(_) | ExprKind::None | ExprKind::Ellipsis
                );
                if !nothing {
                    self.expr(value)?;
                    self.emit(Op::Pop);
                }
            }
            StmtKind::Pass | StmtKind::Global(_) | StmtKind::Nonlocal(_) => {}
        }
        Ok(())
    }

    fn import_from(
        &mut self,
        module: &str,
        names: &[(String, Option<String>)],
        star: bool,
    ) -> Made {
        if module == "__future__" {
            let known = [
                "annotations",
                "division",
                "print_function",
                "absolute_import",
                "unicode_literals",
                "generators",
                "generator_stop",
                "with_statement",
                "nested_scopes",
            ];
            let wrong = names
                .iter()
                .find(|(name, _)| !known.contains(&name.as_str()));
            return match wrong {
                Some((name, _)) => self.err(format!("future feature {name} is not defined")),
                None => Ok(()),
            };
        }
        let at = self.name(module);
        self.emit(Op::Import(at));
        if star {
            self.emit(Op::ImportStar);
            return Ok(());
        }
        for (name, alias) in names {
            let at = self.name(name);
            self.emit(Op::ImportFrom(at));
            self.store(alias.as_deref().unwrap_or(name));
        }
        self.emit(Op::Pop);
        Ok(())
    }

    fn decorator(&mut self, decorator: &'t Expr) -> Made {
        self.expr(decorator)?;
        self.emit(Op::Nothing);
        Ok(())
    }

    fn decorated(&mut self, decorators: &[Expr]) {
        for decorator in decorators.iter().rev() {
            self.line = decorator.line;
            self.emit(Op::Call(1));
        }
    }

    fn branch(&mut self, test: &'t Expr, body: &'t [Stmt], end: usize) -> Made {
        let next = self.label();
        self.condition(test, next)?;
        self.body(body)?;
        self.jump(Op::Jump, end);
        self.put(next);
        Ok(())
    }

    /// Goes to `no` if it is not true.
    fn condition(&mut self, test: &'t Expr, no: usize) -> Made {
        match &test.kind {
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                self.expr(operand)?;
                self.jump(Op::JumpIfTrue, no);
            }
            ExprKind::BoolOp {
                op: BoolOp::And,
                values,
            } => values
                .iter()
                .try_for_each(|value| self.condition(value, no))?,
            _ => {
                self.expr(test)?;
                self.jump(Op::JumpIfFalse, no);
            }
        }
        Ok(())
    }

    fn while_loop(&mut self, test: &'t Expr, body: &'t [Stmt], orelse: &'t [Stmt]) -> Made {
        let (top, last, end) = (self.label(), self.label(), self.label());
        let (depth, line) = (self.depth(), self.line);
        self.put(top);
        let endless = match &test.kind {
            ExprKind::Bool(yes) => *yes,
            ExprKind::Int(n) => *n != 0,
            _ => false,
        };
        if !endless {
            self.condition(test, last)?;
        }
        self.unit().blocks.push(Block::Loop {
            top,
            end,
            depth,
            outside: depth,
        });
        self.body(body)?;
        self.line = line;
        self.jump(Op::JumpBack, top);
        self.unit().blocks.pop();
        self.put_at(last, depth);
        self.body(orelse)?;
        self.put(end);
        Ok(())
    }

    // Ways out

    /// Leaves the last blocks down to `keep` in order, as a `return` or `break` has to.
    fn leave_blocks(&mut self, keep: usize) -> Made {
        let before = self.unit().blocks.clone();
        for at in (keep..before.len()).rev() {
            // What stands here belongs to the blocks around it only.
            let Some(block) = self.unit().blocks.pop() else {
                break;
            };
            match block {
                Block::Loop { .. } => {}
                Block::Try {
                    target,
                    depth,
                    from,
                } => self.guard(from, target, depth),
                Block::Finally(body) => self.body(body)?,
                Block::Handler { depth, name } => {
                    self.emit(Op::RestoreExc(depth));
                    if let Some(name) = name {
                        self.clear(name);
                    }
                }
                Block::With { depth } => {
                    self.emit(Op::LoadTemp(depth));
                    self.exit_call();
                    self.emit(Op::Pop);
                }
            }
            debug_assert_eq!(self.unit().blocks.len(), at);
        }
        // The code after the jump is in them again.
        let here = self.here() + 1;
        for mut block in before.into_iter().skip(keep) {
            if let Block::Try { from, .. } = &mut block {
                *from = here;
            }
            self.unit().blocks.push(block);
        }
        Ok(())
    }

    fn guard(&mut self, from: u32, target: usize, depth: u32) {
        let to = self.here();
        if from < to {
            self.unit().code.guards.push(Guard {
                from,
                to,
                target: target as u32,
                depth,
            });
        }
    }

    fn returns(&mut self, value: Option<&'t Expr>) -> Made {
        let owner = self.unit().scope;
        if self.scopes.all[owner].kind != ScopeKind::Function {
            return self.err("'return' outside function");
        }
        let line = self.line;
        match value {
            Some(value) => self.expr(value)?,
            None => self.emit(Op::None),
        }
        self.line = line;
        let depth = self.depth();
        self.leave_blocks(0)?;
        self.line = line;
        self.emit(Op::Return);
        self.unit().depth = depth - 1;
        Ok(())
    }

    fn leave_loop(&mut self, ends: bool) -> Made {
        let blocks = self.unit().blocks.iter().enumerate().rev();
        let found = blocks.filter_map(|(at, block)| match block {
            Block::Loop {
                top,
                end,
                depth,
                outside,
            } => Some((at, *top, *end, *depth, *outside)),
            _ => None,
        });
        let Some((at, top, end, depth, outside)) = found.take(1).next() else {
            return self.err(match ends {
                true => "'break' outside loop",
                false => "'continue' not properly in loop",
            });
        };
        let before = self.depth();
        self.leave_blocks(at + 1)?;
        let wanted = if ends { outside } else { depth };
        if self.depth() != wanted {
            self.emit(Op::Truncate(wanted));
        }
        match ends {
            true => self.jump(Op::Jump, end),
            false => self.jump(Op::JumpBack, top),
        }
        // `leave_blocks` counted on one step after it.
        let here = self.here();
        for block in self.unit().blocks.iter_mut().skip(at + 1) {
            if let Block::Try { from, .. } = block {
                *from = here;
            }
        }
        self.unit().depth = before;
        Ok(())
    }

    fn try_statement(
        &mut self,
        body: &'t [Stmt],
        handlers: &'t [ExceptHandler],
        orelse: &'t [Stmt],
        finalbody: &'t [Stmt],
    ) -> Made {
        if finalbody.is_empty() {
            return self.try_except(body, handlers, orelse);
        }
        let (target, end) = (self.label(), self.label());
        let (depth, from) = (self.depth(), self.here());
        self.unit().blocks.push(Block::Finally(finalbody));
        self.unit().blocks.push(Block::Try {
            target,
            depth,
            from,
        });
        match handlers.is_empty() {
            true => self.body(body)?,
            false => self.try_except(body, handlers, orelse)?,
        }
        self.end_try();
        self.unit().blocks.pop();
        self.body(finalbody)?;
        self.jump(Op::Jump, end);
        // The way of an exception.
        self.put_at(target, depth + 1);
        self.emit(Op::PushExc);
        let (outer, from) = (self.label(), self.here());
        self.unit()
            .blocks
            .push(Block::Handler { depth, name: None });
        self.unit().blocks.push(Block::Try {
            target: outer,
            depth: depth + 1,
            from,
        });
        self.body(finalbody)?;
        self.end_try();
        self.unit().blocks.pop();
        self.emit(Op::Reraise);
        self.put_at(outer, depth + 2);
        self.emit(Op::Reraise);
        self.put_at(end, depth);
        Ok(())
    }

    /// Ends the guard of the last block.
    fn end_try(&mut self) {
        if let Some(Block::Try {
            target,
            depth,
            from,
        }) = self.unit().blocks.pop()
        {
            self.guard(from, target, depth);
        }
    }

    fn try_except(
        &mut self,
        body: &'t [Stmt],
        handlers: &'t [ExceptHandler],
        orelse: &'t [Stmt],
    ) -> Made {
        let (target, end, outer) = (self.label(), self.label(), self.label());
        let (depth, from) = (self.depth(), self.here());
        self.unit().blocks.push(Block::Try {
            target,
            depth,
            from,
        });
        self.body(body)?;
        self.end_try();
        self.body(orelse)?;
        self.jump(Op::Jump, end);

        self.put_at(target, depth + 1);
        self.emit(Op::PushExc);
        let mut from = self.here();
        for handler in handlers {
            let next = self.label();
            self.line = handler.line;
            if let Some(class) = &handler.exc_type {
                self.expr(class)?;
                self.line = handler.line;
                self.emit(Op::MatchExc);
                self.jump(Op::JumpIfFalse, next);
            }
            let name = handler.name.as_deref();
            match name {
                Some(name) => self.store(name),
                None => self.emit(Op::Pop),
            }
            self.guard(from, outer, depth + 1);
            // An exception out of the handler clears its name, too.
            let inner = self.label();
            from = self.here();
            self.unit().blocks.push(Block::Handler { depth, name });
            self.unit().blocks.push(Block::Try {
                target: inner,
                depth: depth + 1,
                from,
            });
            self.body(&handler.body)?;
            self.end_try();
            self.unit().blocks.pop();
            self.emit(Op::PopExc);
            if let Some(name) = name {
                self.clear(name);
            }
            self.jump(Op::Jump, end);
            self.put_at(inner, depth + 2);
            if let Some(name) = name {
                self.clear(name);
            }
            self.emit(Op::Reraise);
            self.put_at(next, depth + 2);
            from = self.here();
        }
        if handlers.last().is_some_and(|h| h.exc_type.is_some()) {
            self.emit(Op::Reraise);
        }
        self.put_at(outer, depth + 2);
        self.emit(Op::Reraise);
        self.put_at(end, depth);
        Ok(())
    }

    /// Calls the exit function on the top without an exception.
    fn exit_call(&mut self) {
        self.emit(Op::Nothing);
        for _ in 0..3 {
            self.emit(Op::None);
        }
        self.emit(Op::Call(3));
    }

    fn with(&mut self, items: &'t [(Expr, Option<Target>)], body: &'t [Stmt]) -> Made {
        let Some(((value, target), rest)) = items.split_first() else {
            return self.body(body);
        };
        let line = self.line;
        let depth = self.depth();
        self.expr(value)?;
        self.line = line;
        self.emit(Op::WithEnter);
        let (handler, outer, end) = (self.label(), self.label(), self.label());
        let from = self.here();
        self.unit().blocks.push(Block::With { depth });
        self.unit().blocks.push(Block::Try {
            target: handler,
            depth: depth + 1,
            from,
        });
        match target {
            Some(target) => self.assign(target)?,
            None => self.emit(Op::Pop),
        }
        self.with(rest, body)?;
        self.end_try();
        self.unit().blocks.pop();
        self.line = line;
        self.exit_call();
        self.emit(Op::Pop);
        self.jump(Op::Jump, end);

        self.put_at(handler, depth + 2);
        self.emit(Op::PushExc);
        let (from, swallowed) = (self.here(), self.label());
        self.emit(Op::WithExcept);
        self.emit(Op::Call(3));
        self.jump(Op::JumpIfTrue, swallowed);
        self.guard(from, outer, depth + 2);
        self.emit(Op::Reraise);
        self.put_at(swallowed, depth + 3);
        self.emit(Op::Pop);
        self.emit(Op::PopExc);
        self.emit(Op::Pop);
        self.jump(Op::Jump, end);
        self.put_at(outer, depth + 3);
        self.emit(Op::Reraise);
        self.put_at(end, depth);
        Ok(())
    }

    // Places to write to

    /// Takes the value on the top.
    fn assign(&mut self, target: &'t Target) -> Made {
        match target {
            Target::Name(name) => self.store(name),
            Target::Attr { value, attr } => {
                self.expr(value)?;
                let attr = self.own(attr);
                let at = self.name(&attr);
                self.emit(Op::StoreAttr(at));
            }
            Target::Subscript { value, index } => {
                self.expr(value)?;
                match &index.kind {
                    ExprKind::Slice(parts) => {
                        self.slice_parts(parts)?;
                        self.emit(Op::SetSlice);
                    }
                    _ => {
                        self.expr(index)?;
                        self.emit(Op::SetItem);
                    }
                }
            }
            Target::Tuple(all) => {
                let star = all.iter().position(|t| matches!(t, Target::Starred(_)));
                match star {
                    Some(at) => {
                        let after = all.len() - at - 1;
                        self.emit(Op::UnpackStar(at as u16, after as u16));
                    }
                    None => self.emit(Op::UnpackSeq(all.len() as u32)),
                }
                all.iter().try_for_each(|t| self.assign(t))?;
            }
            Target::Starred(one) => self.assign(one)?,
        }
        Ok(())
    }

    fn delete_target(&mut self, target: &'t Target) -> Made {
        match target {
            Target::Name(name) => self.delete(name),
            Target::Attr { value, attr } => {
                self.expr(value)?;
                let attr = self.own(attr);
                let at = self.name(&attr);
                self.emit(Op::DeleteAttr(at));
            }
            Target::Subscript { value, index } => {
                self.expr(value)?;
                match &index.kind {
                    ExprKind::Slice(parts) => {
                        self.slice_parts(parts)?;
                        self.emit(Op::DelSlice);
                    }
                    _ => {
                        self.expr(index)?;
                        self.emit(Op::DelItem);
                    }
                }
            }
            Target::Tuple(all) => all.iter().try_for_each(|t| self.delete_target(t))?,
            Target::Starred(_) => return self.err("cannot delete starred"),
        }
        Ok(())
    }

    fn slice_parts(&mut self, parts: &'t [Option<Box<Expr>>; 3]) -> Made {
        for part in parts {
            match part {
                Some(part) => self.expr(part)?,
                None => self.emit(Op::None),
            }
        }
        Ok(())
    }

    // Functions and classes

    fn qualname(&mut self, name: &str) -> String {
        let global = {
            let own = self.own(name);
            self.scopes.find(self.at, &own) == Place::Global
        };
        let unit = self.unit();
        let around = unit.code.qualname.to_string();
        if unit.scope == 0 || global && name != "<lambda>" && name != "<genexpr>" {
            return name.to_string();
        }
        match unit.code.is_class {
            true => format!("{around}.{name}"),
            false => format!("{around}.<locals>.{name}"),
        }
    }

    /// Leaves the function on the stack. `body` makes its code.
    fn function(
        &mut self,
        node: usize,
        name: &str,
        params: &'t AstParams,
        body: impl FnOnce(&mut Self) -> Made,
    ) -> Made {
        let defaults: Vec<_> = params
            .positional
            .iter()
            .filter_map(|p| p.default.as_ref())
            .collect();
        defaults.iter().try_for_each(|e| self.expr(e))?;
        self.emit(Op::BuildTuple(defaults.len() as u32));
        for param in &params.only_named {
            match &param.default {
                Some(value) => self.expr(value)?,
                None => self.emit(Op::Nothing),
            }
        }
        self.emit(Op::BuildTuple(params.only_named.len() as u32));
        let qualname = self.qualname(name);
        let (line, outside) = (self.line, self.at);
        let Some(scope) = self.scopes.by_address(node) else {
            return self.err("a function without its names");
        };
        self.open(scope, name, &qualname);
        self.parameters(scope, params);
        body(self)?;
        self.line = line;
        let code = self.close()?;
        self.at = outside;
        self.make(scope, code);
        Ok(())
    }

    fn parameters(&mut self, scope: usize, params: &AstParams) {
        let own = |this: &mut Self, name: &String| {
            let name = this.own(name);
            this.slot(scope, &name);
            this.text(&name)
        };
        let positional = params
            .positional
            .iter()
            .map(|p| own(self, &p.name))
            .collect();
        let only_named = params
            .only_named
            .iter()
            .map(|p| own(self, &p.name))
            .collect();
        let made = Params {
            positional,
            only_positional: params.only_positional,
            only_named,
            vararg: params.vararg.as_ref().map(|n| own(self, n)),
            kwarg: params.kwarg.as_ref().map(|n| own(self, n)),
        };
        self.start(scope, made);
    }

    /// The cells at the start of a function: first those of its own parameters.
    fn start(&mut self, scope: usize, params: Params) {
        let count = params.count() as u32;
        let free = self.scopes.all[scope].free.clone();
        for name in &free {
            self.slot(scope, name);
        }
        let own: Vec<(String, bool)> = {
            let scope = &self.scopes.all[scope];
            let cells = scope.order.iter().filter(|n| scope.syms[*n].cell);
            cells.map(|n| (n.clone(), scope.syms[n].param)).collect()
        };
        for (name, param) in &own {
            let slot = self.slot(scope, name);
            self.emit(if *param {
                Op::MakeCell(slot)
            } else {
                Op::NewCell(slot)
            });
        }
        let unit = self.unit();
        unit.code.free = free.len();
        unit.code.plain = params.vararg.is_none()
            && params.kwarg.is_none()
            && params.only_named.is_empty()
            && !unit.code.generator;
        debug_assert!(unit.code.locals.len() >= count as usize + free.len());
        unit.code.params = Arc::new(params);
    }

    /// `defaults named_defaults -> function`, with the cells it takes with it.
    fn make(&mut self, scope: usize, code: Arc<Code>) {
        let free = self.scopes.all[scope].free.clone();
        for name in &free {
            let slot = match self.scopes.find(self.at, name) {
                Place::Cell(scope) => self.slot(scope, name),
                _ => self.free_slot(name),
            };
            self.emit(Op::LoadCell(slot));
        }
        self.emit(Op::BuildTuple(free.len() as u32));
        let unit = self.unit();
        unit.code.codes.push(code);
        let at = unit.code.codes.len() as u32 - 1;
        self.emit(Op::MakeFunction(at));
    }

    fn class(
        &mut self,
        stmt: &'t Stmt,
        name: &'t str,
        args: &'t [CallArg],
        body: &'t [Stmt],
    ) -> Made {
        let line = self.line;
        let qualname = self.qualname(name);
        let outside = self.at;
        let Some(scope) = self.scopes.by_address(address(stmt)) else {
            return self.err("a class without its names");
        };
        self.emit(Op::BuildTuple(0));
        self.emit(Op::BuildTuple(0));
        self.open(scope, name, &qualname);
        self.start(scope, Params::default());
        self.unit().code.doc = doc(body);
        self.body(body)?;
        self.line = line;
        let cell = self.scopes.all[scope]
            .syms
            .get("__class__")
            .is_some_and(|s| s.cell);
        match cell {
            true => {
                let slot = self.slot(scope, "__class__");
                self.emit(Op::LoadCell(slot));
            }
            false => self.emit(Op::None),
        }
        self.emit(Op::Return);
        let code = self.close()?;
        self.at = outside;
        self.make(scope, code);
        self.spread(args)?;
        let at = self.name(name);
        self.line = line;
        self.emit(Op::BuildClass(at));
        Ok(())
    }

    // Match

    fn match_statement(&mut self, subject: &'t Expr, cases: &'t [MatchCase]) -> Made {
        self.expr(subject)?;
        let slot = self.temp();
        self.emit(Op::StoreFast(slot));
        let end = self.label();
        for (i, case) in cases.iter().enumerate() {
            self.line = case.line;
            let next = self.label();
            let last = i + 1 == cases.len();
            if !last && case.guard.is_none() && takes_all(&case.pattern) {
                return self.err(match &case.pattern {
                    Pattern::Name(name) => {
                        format!("name capture '{name}' makes remaining patterns unreachable")
                    }
                    _ => "wildcard makes remaining patterns unreachable".to_string(),
                });
            }
            let mut found = Vec::new();
            self.pattern(&case.pattern, slot, next, &mut found)?;
            for (name, slot) in found {
                self.emit(Op::LoadFast(slot));
                self.store(name);
            }
            if let Some(guard) = &case.guard {
                self.condition(guard, next)?;
            }
            self.body(&case.body)?;
            self.jump(Op::Jump, end);
            self.put(next);
        }
        self.put(end);
        Ok(())
    }

    /// Goes to `no` if the value in `slot` is something else. `found` gets the names in it.
    fn pattern(
        &mut self,
        pattern: &'t Pattern,
        slot: u32,
        no: usize,
        found: &mut Vec<(&'t str, u32)>,
    ) -> Made {
        match pattern {
            Pattern::Any | Pattern::Star(None) => {}
            Pattern::Name(name) | Pattern::Star(Some(name)) => self.found(name, slot, found)?,
            Pattern::As(one, name) => {
                self.pattern(one, slot, no, found)?;
                self.found(name, slot, found)?;
            }
            Pattern::Value(value) | Pattern::Same(value) => {
                self.emit(Op::LoadFast(slot));
                self.expr(value)?;
                self.emit(Op::Compare(match pattern {
                    Pattern::Same(_) => CmpOp::Is,
                    _ => CmpOp::Eq,
                }));
                self.jump(Op::JumpIfFalse, no);
            }
            Pattern::Sequence(all) => {
                let star = all.iter().position(|p| matches!(p, Pattern::Star(_)));
                let least = all.len() - usize::from(star.is_some());
                self.emit(Op::LoadFast(slot));
                self.emit(Op::MatchSeq(least as u32, star.is_some()));
                self.jump(Op::JumpIfFalse, no);
                self.emit(Op::LoadFast(slot));
                match star {
                    Some(at) => {
                        self.emit(Op::UnpackStar(at as u16, (all.len() - at - 1) as u16));
                    }
                    None => self.emit(Op::UnpackSeq(all.len() as u32)),
                }
                self.parts(all.iter(), no, found)?;
            }
            Pattern::Mapping { entries, rest } => {
                self.emit(Op::LoadFast(slot));
                self.emit(Op::MatchMap);
                self.jump(Op::JumpIfFalse, no);
                self.emit(Op::LoadFast(slot));
                for (key, _) in entries {
                    self.expr(key)?;
                }
                self.emit(Op::BuildTuple(entries.len() as u32));
                self.emit(Op::MatchKeys);
                self.values(entries.len(), no);
                self.parts(entries.iter().map(|(_, p)| p), no, found)?;
                if let Some(rest) = rest {
                    self.emit(Op::LoadFast(slot));
                    for (key, _) in entries {
                        self.expr(key)?;
                    }
                    self.emit(Op::BuildTuple(entries.len() as u32));
                    self.emit(Op::MatchRest);
                    let slot = self.temp();
                    self.emit(Op::StoreFast(slot));
                    self.found(rest, slot, found)?;
                }
            }
            Pattern::Class {
                class,
                positional,
                named,
            } => {
                self.emit(Op::LoadFast(slot));
                self.expr(class)?;
                let names: Box<[Name]> = named.iter().map(|(n, _)| self.text(n)).collect();
                let unit = self.unit();
                unit.code.named.push(names);
                let at = unit.code.named.len() as u32 - 1;
                self.emit(Op::MatchClass(positional.len() as u16, at));
                self.values(positional.len() + named.len(), no);
                let all: Vec<&'t Pattern> = positional
                    .iter()
                    .chain(named.iter().map(|(_, p)| p))
                    .collect();
                self.parts(all.into_iter(), no, found)?;
            }
            Pattern::Or(all) => {
                let mut names: Vec<(&'t str, u32)> = Vec::new();
                let yes = self.label();
                for (i, one) in all.iter().enumerate() {
                    if i + 1 < all.len() && takes_all(one) {
                        return self.err(match one {
                            Pattern::Name(name) => format!(
                                "name capture '{name}' makes remaining patterns unreachable"
                            ),
                            _ => "wildcard makes remaining patterns unreachable".to_string(),
                        });
                    }
                    let next = self.label();
                    let mut inside = Vec::new();
                    self.pattern(one, slot, next, &mut inside)?;
                    if i == 0 {
                        names = inside
                            .iter()
                            .map(|(name, _)| (*name, self.temp()))
                            .collect();
                    }
                    for (name, to) in &names {
                        let Some((_, from)) = inside.iter().find(|(n, _)| n == name) else {
                            return self.err("alternative patterns bind different names");
                        };
                        self.emit(Op::LoadFast(*from));
                        self.emit(Op::StoreFast(*to));
                    }
                    if inside.len() != names.len() {
                        return self.err("alternative patterns bind different names");
                    }
                    self.jump(Op::Jump, yes);
                    self.put(next);
                }
                self.jump(Op::Jump, no);
                self.put(yes);
                for (name, slot) in names {
                    self.found(name, slot, found)?;
                }
            }
        }
        Ok(())
    }

    fn found(&mut self, name: &'t str, slot: u32, found: &mut Vec<(&'t str, u32)>) -> Made {
        if found.iter().any(|(n, _)| *n == name) {
            return self.err(format!("multiple assignments to name '{name}' in pattern"));
        }
        found.push((name, slot));
        Ok(())
    }

    /// Unpacks the tuple on the top, or goes to `no` if there is `None`.
    fn values(&mut self, count: usize, no: usize) {
        let slot = self.temp();
        self.emit(Op::StoreFast(slot));
        self.emit(Op::LoadFast(slot));
        self.jump(Op::JumpIfNone, no);
        self.emit(Op::LoadFast(slot));
        self.emit(Op::UnpackSeq(count as u32));
    }

    /// The patterns for the values on the stack, the first on the top.
    fn parts(
        &mut self,
        all: impl ExactSizeIterator<Item = &'t Pattern> + Clone,
        no: usize,
        found: &mut Vec<(&'t str, u32)>,
    ) -> Made {
        let mut slots = Vec::new();
        for _ in 0..all.len() {
            let slot = self.temp();
            self.emit(Op::StoreFast(slot));
            slots.push(slot);
        }
        for (pattern, slot) in all.zip(slots) {
            self.pattern(pattern, slot, no, found)?;
        }
        Ok(())
    }

    // Expressions

    fn all(&mut self, exprs: &'t [Expr]) -> Made {
        exprs.iter().try_for_each(|e| self.expr(e))
    }

    fn expr(&mut self, expr: &'t Expr) -> Made {
        // The left side of a long sum or a long row of calls is deep: it goes in a loop.
        let mut row = Vec::new();
        let mut at = expr;
        loop {
            let inner = match &at.kind {
                ExprKind::Binary { left, .. } => left,
                ExprKind::Attribute { value, .. } | ExprKind::Subscript { value, .. } => value,
                ExprKind::Call { func, args } => {
                    row.push(at);
                    // `a.b(c)` looks for the method and calls it without making an object of it.
                    if let ExprKind::Attribute { value, .. } = &func.kind
                        && plain(args)
                    {
                        at = value;
                    } else {
                        at = func;
                    }
                    continue;
                }
                _ => break,
            };
            row.push(at);
            at = inner;
        }
        self.one(at)?;
        for outer in row.into_iter().rev() {
            self.apply(outer)?;
        }
        Ok(())
    }

    /// What `expr` does with its left side, which is on the stack.
    fn apply(&mut self, expr: &'t Expr) -> Made {
        let line = expr.line;
        match &expr.kind {
            ExprKind::Binary { op, right, .. } => {
                self.expr(right)?;
                self.line = line;
                self.emit(Op::Binary(*op));
            }
            ExprKind::Attribute { attr, .. } => {
                self.line = line;
                let attr = self.own(attr);
                let at = self.name(&attr);
                self.emit(Op::LoadAttr(at));
            }
            ExprKind::Subscript { index, .. } => {
                match &index.kind {
                    ExprKind::Slice(parts) => {
                        self.slice_parts(parts)?;
                        self.line = line;
                        self.emit(Op::GetSlice);
                    }
                    _ => {
                        self.expr(index)?;
                        self.line = line;
                        self.emit(Op::GetItem);
                    }
                };
            }
            ExprKind::Call { func, args } => {
                if !plain(args) {
                    self.line = line;
                    self.emit(Op::Nothing);
                    self.spread(args)?;
                    self.line = line;
                    self.emit(Op::CallSpread);
                    return Ok(());
                }
                self.line = line;
                match &func.kind {
                    ExprKind::Attribute { attr, .. } => {
                        let attr = self.own(attr);
                        let at = self.name(&attr);
                        self.emit(Op::LoadMethod(at));
                    }
                    _ => self.emit(Op::Nothing),
                }
                let mut names = Vec::new();
                for arg in args {
                    match arg {
                        CallArg::Keyword(name, value) => {
                            let name = self.own(name);
                            names.push(self.text(&name));
                            self.expr(value)?;
                        }
                        CallArg::Positional(value) => self.expr(value)?,
                        _ => {}
                    }
                }
                self.line = line;
                let count = args.len() as u32;
                if names.is_empty() {
                    self.emit(Op::Call(count));
                } else {
                    let named = &mut self.unit().code.named;
                    named.push(names.into());
                    let at = named.len() - 1;
                    let Ok(at) = u16::try_from(at) else {
                        return self.err("this function is too large");
                    };
                    self.emit(Op::CallNamed(at, count));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The arguments of a call as a list and a dict.
    fn spread(&mut self, args: &'t [CallArg]) -> Made {
        let mut count = 0;
        let mut list = false;
        for arg in args {
            match arg {
                CallArg::Positional(value) => {
                    self.expr(value)?;
                    match list {
                        true => self.emit(Op::ListAppend(0)),
                        false => count += 1,
                    }
                }
                CallArg::Starred(value) => {
                    if !list {
                        self.emit(Op::BuildList(count));
                        list = true;
                    }
                    self.expr(value)?;
                    self.emit(Op::ArgsExtend);
                }
                _ => {}
            }
        }
        if !list {
            self.emit(Op::BuildList(count));
        }
        self.emit(Op::BuildDict(0));
        for arg in args {
            match arg {
                CallArg::Keyword(name, value) => {
                    let name = self.own(name);
                    self.str(&name);
                    self.expr(value)?;
                    self.emit(Op::BuildDict(1));
                    self.emit(Op::SpreadNamed);
                }
                CallArg::KwStarred(value) => {
                    self.expr(value)?;
                    self.emit(Op::SpreadNamed);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn one(&mut self, expr: &'t Expr) -> Made {
        self.line = expr.line;
        match &expr.kind {
            ExprKind::None => self.emit(Op::None),
            ExprKind::Ellipsis => self.emit(Op::Ellipsis),
            ExprKind::Bool(b) => self.emit(Op::Bool(*b)),
            ExprKind::Int(n) => self.constant(PyVal::Int(*n)),
            ExprKind::Float(x) => self.constant(PyVal::Float(*x)),
            ExprKind::Str(text) => self.str(text),
            ExprKind::Big(n) => {
                let unit = self.unit();
                unit.code.bigs.push(n.clone());
                let at = unit.code.bigs.len() as u32 - 1;
                self.emit(Op::Big(at));
            }
            ExprKind::Bytes(bytes) => {
                // There is no constant for it: the text goes through `bytes`.
                let text: String = bytes.iter().map(|b| char::from(*b)).collect();
                self.str(&text);
                self.emit(Op::Format(b'b', false));
            }
            ExprKind::FString(parts) => self.f_string(parts)?,
            ExprKind::Name(name) => self.load(name),
            ExprKind::List(items) => {
                self.items(items, Op::BuildList, Op::ListExtend, Op::ListAppend(0))?
            }
            ExprKind::Set(items) => {
                self.items(items, Op::BuildSet, Op::SetExtend, Op::SetAdd(0))?
            }
            ExprKind::Tuple(items) => {
                let stars = items.iter().any(|e| matches!(e.kind, ExprKind::Starred(_)));
                if stars {
                    self.items(items, Op::BuildList, Op::ListExtend, Op::ListAppend(0))?;
                    self.emit(Op::ListToTuple);
                } else {
                    self.all(items)?;
                    self.emit(Op::BuildTuple(items.len() as u32));
                }
            }
            ExprKind::Dict(entries) => {
                let plain = entries.iter().take_while(|(key, _)| key.is_some()).count();
                for (key, value) in &entries[..plain] {
                    if let Some(key) = key {
                        self.expr(key)?;
                    }
                    self.expr(value)?;
                }
                self.emit(Op::BuildDict(plain as u32));
                for (key, value) in &entries[plain..] {
                    match key {
                        Some(key) => {
                            self.expr(key)?;
                            self.expr(value)?;
                            self.emit(Op::DictAdd(0));
                        }
                        None => {
                            self.expr(value)?;
                            self.emit(Op::DictExtend);
                        }
                    }
                }
            }
            ExprKind::ListComp { elt, generators } => {
                self.emit(Op::BuildList(0));
                self.comprehension(expr, generators, |this, deep| {
                    this.expr(elt)?;
                    this.emit(Op::ListAppend(deep));
                    Ok(())
                })?;
            }
            ExprKind::SetComp { elt, generators } => {
                self.emit(Op::BuildSet(0));
                self.comprehension(expr, generators, |this, deep| {
                    this.expr(elt)?;
                    this.emit(Op::SetAdd(deep));
                    Ok(())
                })?;
            }
            ExprKind::DictComp {
                key,
                value,
                generators,
            } => {
                self.emit(Op::BuildDict(0));
                self.comprehension(expr, generators, |this, deep| {
                    this.expr(key)?;
                    this.expr(value)?;
                    this.emit(Op::DictAdd(deep));
                    Ok(())
                })?;
            }
            ExprKind::Generator { elt, generators } => self.generator(expr, elt, generators)?,
            ExprKind::Unary { op, operand } => {
                match (op, &operand.kind) {
                    (UnaryOp::Neg, ExprKind::Int(n)) if *n != i64::MIN => {
                        self.constant(PyVal::Int(-n));
                        return Ok(());
                    }
                    (UnaryOp::Neg, ExprKind::Float(x)) => {
                        self.constant(PyVal::Float(-x));
                        return Ok(());
                    }
                    _ => {}
                }
                self.expr(operand)?;
                self.line = expr.line;
                self.emit(Op::Unary(*op));
            }
            ExprKind::BoolOp { op, values } => {
                let end = self.label();
                let jump = match op {
                    BoolOp::And => Op::JumpIfFalseOrPop,
                    BoolOp::Or => Op::JumpIfTrueOrPop,
                };
                for (i, value) in values.iter().enumerate() {
                    self.expr(value)?;
                    if i + 1 < values.len() {
                        self.jump(jump, end);
                    }
                }
                self.put(end);
            }
            ExprKind::Compare {
                left,
                ops,
                comparators,
            } => self.compare(expr, left, ops, comparators)?,
            ExprKind::IfExp { test, body, orelse } => {
                let (no, end) = (self.label(), self.label());
                self.condition(test, no)?;
                let depth = self.depth();
                self.expr(body)?;
                self.jump(Op::Jump, end);
                self.put_at(no, depth);
                self.expr(orelse)?;
                self.put(end);
            }
            ExprKind::Lambda { params, body } => {
                self.function(address(expr), "<lambda>", params, |this| {
                    this.expr(body)?;
                    this.emit(Op::Return);
                    Ok(())
                })?;
            }
            ExprKind::Slice(parts) => {
                self.slice_parts(parts)?;
                self.emit(Op::BuildSlice);
            }
            ExprKind::Named { target, value } => {
                self.expr(value)?;
                self.emit(Op::Dup);
                let mut scope = self.at;
                while self.scopes.all[scope].kind == ScopeKind::Comprehension {
                    scope = self.scopes.all[scope].parent;
                }
                self.store_in(scope, target);
            }
            ExprKind::Starred(_) => return self.err("can't use starred expression here"),
            ExprKind::Yield(value) => {
                match value {
                    Some(value) => self.expr(value)?,
                    None => self.emit(Op::None),
                }
                self.line = expr.line;
                self.emit(Op::Yield);
            }
            ExprKind::YieldFrom(value) => {
                self.expr(value)?;
                self.line = expr.line;
                self.emit(Op::GetIter);
                self.emit(Op::None);
                let (top, end) = (self.label(), self.label());
                self.put(top);
                let depth = self.depth();
                self.jump(Op::Send, end);
                self.emit(Op::Yield);
                self.jump(Op::JumpBack, top);
                self.put_at(end, depth - 1);
            }
            ExprKind::Binary { .. }
            | ExprKind::Attribute { .. }
            | ExprKind::Subscript { .. }
            | ExprKind::Call { .. } => self.expr(expr)?,
        }
        Ok(())
    }

    fn compare(
        &mut self,
        expr: &Expr,
        left: &'t Expr,
        ops: &[CmpOp],
        comparators: &'t [Expr],
    ) -> Made {
        self.expr(left)?;
        let (no, end) = (self.label(), self.label());
        let last = ops.len() - 1;
        for (i, (op, right)) in ops.iter().zip(comparators).enumerate() {
            self.expr(right)?;
            if i < last {
                self.emit(Op::Swap);
                self.emit(Op::Over(1));
            }
            self.line = expr.line;
            self.emit(Op::Compare(*op));
            if i < last {
                self.jump(Op::JumpIfFalseOrPop, no);
            }
        }
        if last > 0 {
            let depth = self.depth();
            self.jump(Op::Jump, end);
            self.put_at(no, depth + 1);
            self.emit(Op::Swap);
            self.emit(Op::Pop);
            self.put(end);
        }
        Ok(())
    }

    /// A list or set with values that may have a star.
    fn items(&mut self, items: &'t [Expr], build: fn(u32) -> Op, extend: Op, append: Op) -> Made {
        let star = |e: &Expr| matches!(e.kind, ExprKind::Starred(_));
        let plain = items.iter().take_while(|e| !star(e)).count();
        self.all(&items[..plain])?;
        self.emit(build(plain as u32));
        for item in &items[plain..] {
            match &item.kind {
                ExprKind::Starred(value) => {
                    self.expr(value)?;
                    self.emit(extend);
                }
                _ => {
                    self.expr(item)?;
                    self.emit(append);
                }
            }
        }
        Ok(())
    }

    fn f_string(&mut self, parts: &'t [FStringPart]) -> Made {
        for part in parts {
            match part {
                FStringPart::Literal(text) => self.str(text),
                FStringPart::Formatted {
                    expr,
                    format_spec,
                    conversion,
                } => {
                    self.expr(expr)?;
                    if let Some(spec) = format_spec {
                        self.f_string(spec)?;
                    }
                    let conversion = conversion.map_or(0, |c| c as u8);
                    self.emit(Op::Format(conversion, format_spec.is_some()));
                }
            }
        }
        if let [FStringPart::Literal(_)] = parts {
            return Ok(());
        }
        self.emit(Op::BuildText(parts.len() as u32));
        Ok(())
    }

    /// A comprehension into the list, set or dict on the top. `add` gets how many iterators are
    /// over that.
    fn comprehension(
        &mut self,
        expr: &'t Expr,
        generators: &'t [Comprehension],
        add: impl FnOnce(&mut Self, u32) -> Made,
    ) -> Made {
        self.expr(&generators[0].iter)?;
        self.emit(Op::GetIter);
        let outside = self.at;
        let Some(scope) = self.scopes.by_address(address(expr)) else {
            return self.err("a comprehension without its names");
        };
        self.at = scope;
        let cells: Vec<String> = {
            let scope = &self.scopes.all[scope];
            scope
                .order
                .iter()
                .filter(|n| scope.syms[*n].cell)
                .cloned()
                .collect()
        };
        for name in &cells {
            let slot = self.slot(scope, name);
            self.emit(Op::NewCell(slot));
        }
        self.loops(generators, add)?;
        self.at = outside;
        Ok(())
    }

    /// The loops of a comprehension; the iterator of the first is on the top.
    fn loops(
        &mut self,
        generators: &'t [Comprehension],
        add: impl FnOnce(&mut Self, u32) -> Made,
    ) -> Made {
        let mut ends = Vec::new();
        for (i, c) in generators.iter().enumerate() {
            if i > 0 {
                self.expr(&c.iter)?;
                self.emit(Op::GetIter);
            }
            let (top, end) = (self.label(), self.label());
            self.put(top);
            let depth = self.depth();
            self.jump(Op::ForIter, end);
            self.assign(&c.target)?;
            for test in &c.ifs {
                self.condition(test, top)?;
            }
            ends.push((top, end, depth));
        }
        add(self, generators.len() as u32)?;
        for (top, end, depth) in ends.into_iter().rev() {
            self.jump(Op::JumpBack, top);
            self.put_at(end, depth - 1);
        }
        Ok(())
    }

    fn generator(
        &mut self,
        expr: &'t Expr,
        elt: &'t Expr,
        generators: &'t [Comprehension],
    ) -> Made {
        let (line, outside) = (self.line, self.at);
        let Some(scope) = self.scopes.by_address(address(expr)) else {
            return self.err("a generator without its names");
        };
        let qualname = self.qualname("<genexpr>");
        self.emit(Op::BuildTuple(0));
        self.emit(Op::BuildTuple(0));
        self.open(scope, "<genexpr>", &qualname);
        self.slot(scope, ".0");
        let first = self.text(".0");
        let params = Params {
            positional: vec![first],
            only_positional: 1,
            ..Params::default()
        };
        self.start(scope, params);
        self.emit(Op::LoadFast(0));
        self.loops(generators, |this, _| {
            this.expr(elt)?;
            this.emit(Op::Yield);
            this.emit(Op::Pop);
            Ok(())
        })?;
        self.emit(Op::None);
        self.emit(Op::Return);
        let code = self.close()?;
        self.at = outside;
        self.make(scope, code);
        self.emit(Op::Nothing);
        self.expr(&generators[0].iter)?;
        self.line = line;
        self.emit(Op::GetIter);
        self.emit(Op::Call(1));
        Ok(())
    }
}

/// Whether a call has only values and names, no stars.
fn plain(args: &[CallArg]) -> bool {
    let star = |arg: &CallArg| matches!(arg, CallArg::Starred(_) | CallArg::KwStarred(_));
    !args.iter().any(star)
}

fn takes_all(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Any | Pattern::Name(_) => true,
        Pattern::As(one, _) => takes_all(one),
        Pattern::Or(all) => all.iter().any(takes_all),
        _ => false,
    }
}
