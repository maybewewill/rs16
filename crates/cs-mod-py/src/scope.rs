//! Finds out for every function, class and comprehension which names are its own variables.

use std::collections::{BTreeMap, HashMap};

use crate::ast::{
    CallArg, Comprehension, Expr, ExprKind, FStringPart, Params, Pattern, Program, Stmt, StmtKind,
    Target,
};
use crate::error::PyError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Module,
    Function,
    Class,
    /// A list, set or dict comprehension: its variables are in the function around it, where
    /// nothing else sees them.
    Comprehension,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Sym {
    pub bound: bool,
    pub used: bool,
    pub param: bool,
    pub global: bool,
    pub nonlocal: bool,
    /// A function inside uses it, too.
    pub cell: bool,
}

#[derive(Debug)]
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: usize,
    pub syms: BTreeMap<String, Sym>,
    /// In the order in which they came.
    pub order: Vec<String>,
    /// The variables of the functions around it that it uses.
    pub free: Vec<String>,
    pub generator: bool,
    /// The name of the class around it, for names as `__x`.
    pub class: Option<String>,
    /// The comprehensions in it, for their variables.
    pub inside: Vec<usize>,
}

/// Where a name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A variable of this scope.
    Own(usize),
    /// The same, but in a cell.
    Cell(usize),
    /// In a cell that came with the function.
    Free,
    Global,
    /// In the names of the class body; if it is not there, it is looked for as the other says.
    Class,
}

#[derive(Debug)]
pub struct Scopes {
    pub all: Vec<Scope>,
    by_node: HashMap<usize, usize>,
}

/// The address of a part of the tree, which does not move while it is compiled.
pub fn address<T>(node: &T) -> usize {
    std::ptr::from_ref(node) as usize
}

/// `__x` in a class is `_Class__x`.
pub fn mangled(class: Option<&str>, name: &str) -> Option<String> {
    if !name.starts_with("__") || name.ends_with("__") || name.contains('.') {
        return None;
    }
    let class = class?.trim_start_matches('_');
    (!class.is_empty()).then(|| format!("_{class}{name}"))
}

impl Scopes {
    pub fn by_address(&self, node: usize) -> Option<usize> {
        self.by_node.get(&node).copied()
    }

    /// The function, class or file whose frame has the variables of `scope`.
    pub fn owner(&self, mut scope: usize) -> usize {
        while self.all[scope].kind == ScopeKind::Comprehension {
            scope = self.all[scope].parent;
        }
        scope
    }

    /// Where `name` is for the code in `scope`.
    pub fn find(&self, scope: usize, name: &str) -> Place {
        let mut at = scope;
        loop {
            let here = &self.all[at];
            let sym = here.syms.get(name).copied().unwrap_or_default();
            match here.kind {
                ScopeKind::Module => return Place::Global,
                ScopeKind::Comprehension => {
                    if sym.bound {
                        return if sym.cell {
                            Place::Cell(at)
                        } else {
                            Place::Own(at)
                        };
                    }
                    at = here.parent;
                    // A comprehension does not see the names of the class body around it.
                    if self.all[at].kind == ScopeKind::Class {
                        return match here.is_free(&self.all[at], name) {
                            true => Place::Free,
                            false => Place::Global,
                        };
                    }
                }
                ScopeKind::Class => {
                    if sym.global {
                        return Place::Global;
                    }
                    if sym.nonlocal {
                        return Place::Free;
                    }
                    if name == "__class__" && sym.cell {
                        return Place::Cell(at);
                    }
                    return Place::Class;
                }
                ScopeKind::Function => {
                    if sym.global {
                        return Place::Global;
                    }
                    if sym.bound && !sym.nonlocal {
                        return if sym.cell {
                            Place::Cell(at)
                        } else {
                            Place::Own(at)
                        };
                    }
                    return match here.free.iter().any(|n| n == name) {
                        true => Place::Free,
                        false => Place::Global,
                    };
                }
            }
        }
    }
}

impl Scope {
    fn is_free(&self, class: &Self, name: &str) -> bool {
        class.free.iter().any(|n| n == name)
    }
}

struct Finder<'a> {
    file: &'a str,
    scopes: Scopes,
    at: usize,
    line: usize,
}

type Found = Result<(), PyError>;

pub fn find_scopes(file: &str, program: &Program) -> Result<Scopes, PyError> {
    let mut finder = Finder {
        file,
        scopes: Scopes {
            all: Vec::new(),
            by_node: HashMap::new(),
        },
        at: 0,
        line: 1,
    };
    finder.open(ScopeKind::Module, 0, None);
    finder.body(&program.body)?;
    for scope in 0..finder.scopes.all.len() {
        finder.resolve(scope)?;
    }
    Ok(finder.scopes)
}

impl Finder<'_> {
    fn err(&self, msg: impl Into<String>) -> PyError {
        PyError::syntax(self.file, self.line, 1, msg)
    }

    fn open(&mut self, kind: ScopeKind, node: usize, class: Option<&str>) -> usize {
        let id = self.scopes.all.len();
        let around = self.scopes.all.get(self.at).and_then(|s| s.class.clone());
        self.scopes.all.push(Scope {
            kind,
            parent: self.at,
            syms: BTreeMap::new(),
            order: Vec::new(),
            free: Vec::new(),
            generator: false,
            class: class.map(str::to_string).or(around),
            inside: Vec::new(),
        });
        self.scopes.by_node.insert(node, id);
        if kind == ScopeKind::Comprehension {
            let owner = self.scopes.owner(id);
            self.scopes.all[owner].inside.push(id);
        }
        id
    }

    fn inside(&mut self, scope: usize, work: impl FnOnce(&mut Self) -> Found) -> Found {
        let before = std::mem::replace(&mut self.at, scope);
        let result = work(self);
        self.at = before;
        result
    }

    fn sym(&mut self, scope: usize, name: &str) -> &mut Sym {
        let scope = &mut self.scopes.all[scope];
        let name = mangled(scope.class.as_deref(), name).unwrap_or_else(|| name.to_string());
        if !scope.syms.contains_key(&name) {
            scope.order.push(name.clone());
        }
        scope.syms.entry(name).or_default()
    }

    fn uses(&mut self, name: &str) {
        self.sym(self.at, name).used = true;
        // `super()` without anything uses the class around the function.
        if name == "super" {
            self.sym(self.at, "__class__").used = true;
        }
    }

    fn binds(&mut self, name: &str) {
        self.sym(self.at, name).bound = true;
    }

    fn body(&mut self, body: &[Stmt]) -> Found {
        body.iter().try_for_each(|stmt| self.stmt(stmt))
    }

    fn all(&mut self, exprs: &[Expr]) -> Found {
        exprs.iter().try_for_each(|e| self.expr(e))
    }

    fn some(&mut self, expr: Option<&Expr>) -> Found {
        expr.map_or(Ok(()), |e| self.expr(e))
    }

    fn stmt(&mut self, stmt: &Stmt) -> Found {
        self.line = stmt.line;
        match &stmt.kind {
            StmtKind::Import(names) => {
                for (module, alias) in names {
                    let top = module.split('.').next().unwrap_or(module);
                    self.binds(alias.as_deref().unwrap_or(top));
                }
            }
            StmtKind::FromImport {
                names,
                star,
                module,
            } => {
                if *star && self.scopes.all[self.at].kind != ScopeKind::Module {
                    return Err(self.err("import * only allowed at module level"));
                }
                if module == "__future__" {
                    return Ok(());
                }
                for (name, alias) in names {
                    self.binds(alias.as_deref().unwrap_or(name));
                }
            }
            StmtKind::FuncDef {
                name,
                params,
                decorators,
                body,
            } => {
                self.all(decorators)?;
                self.defaults(params)?;
                self.binds(name);
                self.function(address(stmt), params, |this| this.body(body))?;
            }
            StmtKind::ClassDef {
                name,
                args,
                decorators,
                body,
            } => {
                self.all(decorators)?;
                self.args(args)?;
                self.binds(name);
                let scope = self.open(ScopeKind::Class, address(stmt), Some(name));
                self.inside(scope, |this| this.body(body))?;
            }
            StmtKind::Return(value) => self.some(value.as_ref())?,
            StmtKind::Assign { targets, value } => {
                self.expr(value)?;
                targets.iter().try_for_each(|t| self.target(t))?;
            }
            StmtKind::Annotated { target, value, .. } => {
                self.some(value.as_ref())?;
                self.target(target)?;
            }
            StmtKind::AugAssign { target, value, .. } => {
                if let Target::Name(name) = target {
                    self.uses(name);
                }
                self.expr(value)?;
                self.target(target)?;
            }
            StmtKind::If {
                test,
                body,
                elifs,
                orelse,
            } => {
                self.expr(test)?;
                self.body(body)?;
                for (test, body) in elifs {
                    self.expr(test)?;
                    self.body(body)?;
                }
                self.body(orelse)?;
            }
            StmtKind::While { test, body, orelse } => {
                self.expr(test)?;
                self.body(body)?;
                self.body(orelse)?;
            }
            StmtKind::For {
                target,
                iter,
                body,
                orelse,
            } => {
                self.expr(iter)?;
                self.target(target)?;
                self.body(body)?;
                self.body(orelse)?;
            }
            StmtKind::Try {
                body,
                handlers,
                orelse,
                finalbody,
            } => {
                self.body(body)?;
                for handler in handlers {
                    self.line = handler.line;
                    self.some(handler.exc_type.as_ref())?;
                    if let Some(name) = &handler.name {
                        self.binds(name);
                    }
                    self.body(&handler.body)?;
                }
                self.body(orelse)?;
                self.body(finalbody)?;
            }
            StmtKind::With { items, body } => {
                for (value, target) in items {
                    self.expr(value)?;
                    if let Some(target) = target {
                        self.target(target)?;
                    }
                }
                self.body(body)?;
            }
            StmtKind::Match { subject, cases } => {
                self.expr(subject)?;
                for case in cases {
                    self.line = case.line;
                    self.pattern(&case.pattern)?;
                    self.some(case.guard.as_ref())?;
                    self.body(&case.body)?;
                }
            }
            StmtKind::Raise { exc, cause } => {
                self.some(exc.as_ref())?;
                self.some(cause.as_ref())?;
            }
            StmtKind::Assert { test, msg } => {
                self.expr(test)?;
                self.some(msg.as_ref())?;
            }
            StmtKind::Delete(targets) => targets.iter().try_for_each(|t| self.target(t))?,
            StmtKind::Global(names) => self.declared(names, true)?,
            StmtKind::Nonlocal(names) => self.declared(names, false)?,
            StmtKind::Expr(value) => self.expr(value)?,
            StmtKind::Pass | StmtKind::Break | StmtKind::Continue => {}
        }
        Ok(())
    }

    fn declared(&mut self, names: &[String], global: bool) -> Found {
        let word = if global { "global" } else { "nonlocal" };
        let module = self.scopes.all[self.at].kind == ScopeKind::Module;
        if module && !global {
            return Err(self.err("nonlocal declaration not allowed at module level"));
        }
        for name in names {
            let sym = *self.sym(self.at, name);
            let why = if sym.param {
                format!("name '{name}' is parameter and {word}")
            } else if sym.bound && !sym.global && !sym.nonlocal {
                format!("name '{name}' is assigned to before {word} declaration")
            } else if sym.used && !sym.global && !sym.nonlocal {
                format!("name '{name}' is used prior to {word} declaration")
            } else if (global && sym.nonlocal) || (!global && sym.global) {
                format!("name '{name}' is nonlocal and global")
            } else {
                String::new()
            };
            if !why.is_empty() && !module {
                return Err(self.err(why));
            }
            let sym = self.sym(self.at, name);
            sym.global |= global;
            sym.nonlocal |= !global;
        }
        Ok(())
    }

    fn target(&mut self, target: &Target) -> Found {
        match target {
            Target::Name(name) => self.binds(name),
            Target::Attr { value, .. } => self.expr(value)?,
            Target::Subscript { value, index } => {
                self.expr(value)?;
                self.expr(index)?;
            }
            Target::Tuple(all) => all.iter().try_for_each(|t| self.target(t))?,
            Target::Starred(one) => self.target(one)?,
        }
        Ok(())
    }

    fn pattern(&mut self, pattern: &Pattern) -> Found {
        match pattern {
            Pattern::Any | Pattern::Star(None) => {}
            Pattern::Name(name) | Pattern::Star(Some(name)) => self.binds(name),
            Pattern::Value(e) | Pattern::Same(e) => self.expr(e)?,
            Pattern::Sequence(all) | Pattern::Or(all) => {
                all.iter().try_for_each(|p| self.pattern(p))?;
            }
            Pattern::Mapping { entries, rest } => {
                for (key, pattern) in entries {
                    self.expr(key)?;
                    self.pattern(pattern)?;
                }
                if let Some(rest) = rest {
                    self.binds(rest);
                }
            }
            Pattern::Class {
                class,
                positional,
                named,
            } => {
                self.expr(class)?;
                positional.iter().try_for_each(|p| self.pattern(p))?;
                named.iter().try_for_each(|(_, p)| self.pattern(p))?;
            }
            Pattern::As(one, name) => {
                self.pattern(one)?;
                self.binds(name);
            }
        }
        Ok(())
    }

    fn defaults(&mut self, params: &Params) -> Found {
        let all = params.positional.iter().chain(&params.only_named);
        for param in all {
            self.some(param.default.as_ref())?;
        }
        Ok(())
    }

    fn function(
        &mut self,
        node: usize,
        params: &Params,
        body: impl FnOnce(&mut Self) -> Found,
    ) -> Found {
        let scope = self.open(ScopeKind::Function, node, None);
        self.inside(scope, |this| {
            let names = params
                .positional
                .iter()
                .chain(&params.only_named)
                .map(|p| &p.name);
            for name in names.chain(&params.vararg).chain(&params.kwarg) {
                let sym = this.sym(scope, name);
                (sym.bound, sym.param) = (true, true);
            }
            body(this)
        })
    }

    fn args(&mut self, args: &[CallArg]) -> Found {
        for arg in args {
            let (CallArg::Positional(e)
            | CallArg::Starred(e)
            | CallArg::Keyword(_, e)
            | CallArg::KwStarred(e)) = arg;
            self.expr(e)?;
        }
        Ok(())
    }

    fn comprehension(
        &mut self,
        node: &Expr,
        elts: &[&Expr],
        generators: &[Comprehension],
    ) -> Found {
        let Some(first) = generators.first() else {
            return Ok(());
        };
        self.expr(&first.iter)?;
        let lazy = matches!(node.kind, ExprKind::Generator { .. });
        let kind = if lazy {
            ScopeKind::Function
        } else {
            ScopeKind::Comprehension
        };
        let scope = self.open(kind, address(node), None);
        self.inside(scope, |this| {
            if lazy {
                let sym = this.sym(scope, ".0");
                (sym.bound, sym.param) = (true, true);
                this.scopes.all[scope].generator = true;
            }
            for (i, c) in generators.iter().enumerate() {
                if i > 0 {
                    this.expr(&c.iter)?;
                }
                this.target(&c.target)?;
                this.all(&c.ifs)?;
            }
            elts.iter().try_for_each(|e| this.expr(e))
        })
    }

    fn parts(&mut self, parts: &[FStringPart]) -> Found {
        for part in parts {
            if let FStringPart::Formatted {
                expr, format_spec, ..
            } = part
            {
                self.expr(expr)?;
                self.parts(format_spec.as_deref().unwrap_or_default())?;
            }
        }
        Ok(())
    }

    fn yields(&mut self, word: &str) -> Found {
        let scope = &mut self.scopes.all[self.at];
        if scope.kind != ScopeKind::Function {
            let why = match scope.kind {
                ScopeKind::Comprehension => format!("'{word}' inside list comprehension"),
                _ => format!("'{word}' outside function"),
            };
            return Err(self.err(why));
        }
        scope.generator = true;
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Found {
        // The left side of a long sum or a long row of calls is deep: it goes in a loop.
        let mut at = expr;
        loop {
            at = match &at.kind {
                ExprKind::Binary { left, right, .. } => {
                    self.expr(right)?;
                    left
                }
                ExprKind::Attribute { value, .. } => value,
                ExprKind::Subscript { value, index } => {
                    self.expr(index)?;
                    value
                }
                ExprKind::Call { func, args } => {
                    self.args(args)?;
                    func
                }
                _ => return self.one(at),
            };
        }
    }

    fn one(&mut self, expr: &Expr) -> Found {
        self.line = expr.line;
        match &expr.kind {
            ExprKind::Name(name) => self.uses(name),
            ExprKind::FString(parts) => self.parts(parts)?,
            ExprKind::List(items) | ExprKind::Tuple(items) | ExprKind::Set(items) => {
                self.all(items)?;
            }
            ExprKind::Dict(entries) => {
                for (key, value) in entries {
                    self.some(key.as_ref())?;
                    self.expr(value)?;
                }
            }
            ExprKind::ListComp { elt, generators }
            | ExprKind::SetComp { elt, generators }
            | ExprKind::Generator { elt, generators } => {
                self.comprehension(expr, &[elt], generators)?;
            }
            ExprKind::DictComp {
                key,
                value,
                generators,
            } => self.comprehension(expr, &[key, value], generators)?,
            ExprKind::Unary { operand: e, .. } | ExprKind::Starred(e) => self.expr(e)?,
            ExprKind::Yield(value) => {
                self.yields("yield")?;
                self.some(value.as_deref())?;
            }
            ExprKind::YieldFrom(value) => {
                self.yields("yield from")?;
                self.expr(value)?;
            }
            ExprKind::BoolOp { values, .. } => self.all(values)?,
            ExprKind::Compare {
                left, comparators, ..
            } => {
                self.expr(left)?;
                self.all(comparators)?;
            }
            ExprKind::IfExp { test, body, orelse } => {
                self.expr(test)?;
                self.expr(body)?;
                self.expr(orelse)?;
            }
            ExprKind::Lambda { params, body } => {
                self.defaults(params)?;
                self.function(address(expr), params, |this| this.expr(body))?;
            }
            ExprKind::Slice(parts) => {
                parts.iter().try_for_each(|e| self.some(e.as_deref()))?;
            }
            ExprKind::Named { target, value } => {
                self.expr(value)?;
                // It belongs to the function around the comprehensions.
                let mut scope = self.at;
                while self.scopes.all[scope].kind == ScopeKind::Comprehension
                    || self.scopes.all[scope].syms.contains_key(".0")
                {
                    let sym = self.sym(scope, target);
                    if sym.bound {
                        let why = format!(
                            "assignment expression cannot rebind comprehension iteration variable \
                             '{target}'"
                        );
                        return Err(self.err(why));
                    }
                    sym.used = true;
                    let lazy = self.scopes.all[scope].kind == ScopeKind::Function;
                    let parent = self.scopes.all[scope].parent;
                    if lazy {
                        // In the function that a generator is, it comes from outside.
                        let module = self.scopes.all[parent].kind == ScopeKind::Module;
                        let sym = self.sym(scope, target);
                        (sym.global, sym.nonlocal) = (module, !module);
                    }
                    scope = parent;
                }
                if self.scopes.all[scope].kind == ScopeKind::Class && scope != self.at {
                    let why = "assignment expression within a comprehension cannot be used in a \
                               class body";
                    return Err(self.err(why));
                }
                self.sym(scope, target).bound = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Looks for the variables that `scope` takes from the functions around it.
    fn resolve(&mut self, scope: usize) -> Found {
        let names = self.scopes.all[scope].order.clone();
        for name in names {
            let here = &self.scopes.all[scope];
            let sym = here.syms[&name];
            if sym.global || here.kind == ScopeKind::Module {
                continue;
            }
            // Read before it is written, a name of a class is one of the module.
            if sym.bound && !sym.nonlocal {
                continue;
            }
            let found = self.look_up(scope, &name);
            if !found && sym.nonlocal {
                return Err(self.err(format!("no binding for nonlocal '{name}' found")));
            }
        }
        Ok(())
    }

    /// Whether a function around `from` has the variable. Then it gets a cell, and all between
    /// them hand it on.
    fn look_up(&mut self, from: usize, name: &str) -> bool {
        let mut between = vec![from];
        let mut at = from;
        while at != 0 {
            at = self.scopes.all[at].parent;
            let scope = &mut self.scopes.all[at];
            let sym = scope.syms.get(name).copied().unwrap_or_default();
            let crosses = |all: &[Scope]| {
                between
                    .iter()
                    .any(|s| all[*s].kind != ScopeKind::Comprehension)
            };
            match scope.kind {
                ScopeKind::Module => return false,
                ScopeKind::Class if name == "__class__" => {
                    if !scope.syms.contains_key(name) {
                        scope.order.push(name.to_string());
                    }
                    let has = scope.syms.entry(name.to_string()).or_default();
                    (has.bound, has.cell) = (true, true);
                }
                ScopeKind::Class => {
                    between.push(at);
                    continue;
                }
                _ if sym.global => return false,
                _ if sym.bound && !sym.nonlocal => {
                    let cell = crosses(&self.scopes.all);
                    if let Some(sym) = self.scopes.all[at].syms.get_mut(name) {
                        sym.cell |= cell;
                    }
                    if !cell {
                        return true;
                    }
                }
                _ => {
                    between.push(at);
                    continue;
                }
            }
            for scope in between {
                let scope = &mut self.scopes.all[scope];
                let hands_on = scope.kind != ScopeKind::Comprehension;
                if hands_on && !scope.free.iter().any(|n| n == name) {
                    scope.free.push(name.to_string());
                }
            }
            return true;
        }
        false
    }
}
