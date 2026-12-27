//! Python 3 Abstract Syntax Tree nodes for `cs-mod-py`.

use crate::bigint::BigInt;

#[derive(Debug, Clone)]
pub struct Program {
    pub body: Vec<Stmt>,
    /// The functions that the server is to call and that have a `yield`, and the line of their
    /// first one: a call only makes a generator, nothing in them runs.
    pub with_yield: Vec<(String, usize)>,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: usize,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone, Default)]
pub struct Params {
    pub positional: Vec<Param>,
    /// So many of `positional` stand before a `/` and cannot be given by their names.
    pub only_positional: usize,
    pub vararg: Option<String>,
    /// Those after a `*`, which are given by their names.
    pub only_named: Vec<Param>,
    pub kwarg: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExceptHandler {
    pub exc_type: Option<Expr>,
    pub name: Option<String>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum Target {
    Name(String),
    Attr { value: Box<Expr>, attr: String },
    Subscript { value: Box<Expr>, index: Box<Expr> },
    Tuple(Vec<Target>),
    Starred(Box<Target>),
}

/// One `case` of a `match`.
#[derive(Debug, Clone)]
pub struct MatchCase {
    pub line: usize,
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    /// `_`
    Any,
    Name(String),
    /// Compared with `==`.
    Value(Expr),
    /// `None`, `True` and `False`, compared with `is`.
    Same(Expr),
    Sequence(Vec<Pattern>),
    /// `*rest` or `*_` in a sequence.
    Star(Option<String>),
    Mapping {
        entries: Vec<(Expr, Pattern)>,
        rest: Option<String>,
    },
    Class {
        class: Expr,
        positional: Vec<Pattern>,
        named: Vec<(String, Pattern)>,
    },
    Or(Vec<Pattern>),
    As(Box<Pattern>, String),
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Import(Vec<(String, Option<String>)>),
    FromImport {
        module: String,
        names: Vec<(String, Option<String>)>,
        star: bool,
    },
    FuncDef {
        name: String,
        params: Params,
        decorators: Vec<Expr>,
        body: Vec<Stmt>,
    },
    ClassDef {
        name: String,
        args: Vec<CallArg>,
        decorators: Vec<Expr>,
        body: Vec<Stmt>,
    },
    Return(Option<Expr>),
    Assign {
        targets: Vec<Target>,
        value: Expr,
    },
    /// `x: int` and `x: int = 0`; the annotation is only kept as a text.
    Annotated {
        target: Target,
        annotation: String,
        value: Option<Expr>,
    },
    AugAssign {
        target: Target,
        op: BinOp,
        value: Expr,
    },
    If {
        test: Expr,
        body: Vec<Stmt>,
        elifs: Vec<(Expr, Vec<Stmt>)>,
        orelse: Vec<Stmt>,
    },
    While {
        test: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    For {
        target: Target,
        iter: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    Try {
        body: Vec<Stmt>,
        handlers: Vec<ExceptHandler>,
        orelse: Vec<Stmt>,
        finalbody: Vec<Stmt>,
    },
    With {
        items: Vec<(Expr, Option<Target>)>,
        body: Vec<Stmt>,
    },
    Match {
        subject: Expr,
        cases: Vec<MatchCase>,
    },
    Raise {
        exc: Option<Expr>,
        cause: Option<Expr>,
    },
    Assert {
        test: Expr,
        msg: Option<Expr>,
    },
    Delete(Vec<Target>),
    Global(Vec<String>),
    Nonlocal(Vec<String>),
    Pass,
    Break,
    Continue,
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub line: usize,
    pub kind: ExprKind,
}

#[derive(Debug, Clone)]
pub enum FStringPart {
    Literal(String),
    Formatted {
        expr: Expr,
        /// The format after `:`, in which there may be more values.
        format_spec: Option<Vec<FStringPart>>,
        conversion: Option<char>,
    },
}

#[derive(Debug, Clone)]
pub struct Comprehension {
    pub target: Target,
    pub iter: Expr,
    pub ifs: Vec<Expr>,
}

#[derive(Debug, Clone)]
pub enum CallArg {
    Positional(Expr),
    Starred(Expr),
    Keyword(String, Expr),
    KwStarred(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Pos,
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    LShift,
    RShift,
    BitOr,
    BitXor,
    BitAnd,
    MatMul,
}

impl BinOp {
    pub fn sign(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::FloorDiv => "//",
            Self::Mod => "%",
            Self::Pow => "**",
            Self::LShift => "<<",
            Self::RShift => ">>",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::BitAnd => "&",
            Self::MatMul => "@",
        }
    }

    /// The methods of a class for `a + b`, for the same from the right side, and for `a += b`.
    pub fn methods(self) -> [&'static str; 3] {
        match self {
            Self::Add => ["__add__", "__radd__", "__iadd__"],
            Self::Sub => ["__sub__", "__rsub__", "__isub__"],
            Self::Mul => ["__mul__", "__rmul__", "__imul__"],
            Self::Div => ["__truediv__", "__rtruediv__", "__itruediv__"],
            Self::FloorDiv => ["__floordiv__", "__rfloordiv__", "__ifloordiv__"],
            Self::Mod => ["__mod__", "__rmod__", "__imod__"],
            Self::Pow => ["__pow__", "__rpow__", "__ipow__"],
            Self::LShift => ["__lshift__", "__rlshift__", "__ilshift__"],
            Self::RShift => ["__rshift__", "__rrshift__", "__irshift__"],
            Self::BitOr => ["__or__", "__ror__", "__ior__"],
            Self::BitXor => ["__xor__", "__rxor__", "__ixor__"],
            Self::BitAnd => ["__and__", "__rand__", "__iand__"],
            Self::MatMul => ["__matmul__", "__rmatmul__", "__imatmul__"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOp {
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Lt,
    LtE,
    Gt,
    GtE,
    In,
    NotIn,
    Is,
    IsNot,
}

impl CmpOp {
    pub fn sign(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::Lt => "<",
            Self::LtE => "<=",
            Self::Gt => ">",
            Self::GtE => ">=",
            Self::In => "in",
            Self::NotIn => "not in",
            Self::Is => "is",
            Self::IsNot => "is not",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    None,
    Ellipsis,
    Bool(bool),
    Int(i64),
    Big(BigInt),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    FString(Vec<FStringPart>),
    Name(String),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Set(Vec<Expr>),
    /// A value without a key is `**value`.
    Dict(Vec<(Option<Expr>, Expr)>),
    ListComp {
        elt: Box<Expr>,
        generators: Vec<Comprehension>,
    },
    SetComp {
        elt: Box<Expr>,
        generators: Vec<Comprehension>,
    },
    DictComp {
        key: Box<Expr>,
        value: Box<Expr>,
        generators: Vec<Comprehension>,
    },
    Generator {
        elt: Box<Expr>,
        generators: Vec<Comprehension>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinOp,
        right: Box<Expr>,
    },
    BoolOp {
        op: BoolOp,
        values: Vec<Expr>,
    },
    Compare {
        left: Box<Expr>,
        ops: Vec<CmpOp>,
        comparators: Vec<Expr>,
    },
    IfExp {
        test: Box<Expr>,
        body: Box<Expr>,
        orelse: Box<Expr>,
    },
    Lambda {
        params: Params,
        body: Box<Expr>,
    },
    Call {
        func: Box<Expr>,
        args: Vec<CallArg>,
    },
    Attribute {
        value: Box<Expr>,
        attr: String,
    },
    Subscript {
        value: Box<Expr>,
        index: Box<Expr>,
    },
    /// `1:2:3` between square brackets.
    Slice([Option<Box<Expr>>; 3]),
    Named {
        target: String,
        value: Box<Expr>,
    },
    Starred(Box<Expr>),
    Yield(Option<Box<Expr>>),
    YieldFrom(Box<Expr>),
}

/// A part of the tree that still has to be dropped. The parts are dropped one after the other: a
/// long sum is a deep tree, and the way down it does not fit on the stack.
enum DropNode {
    Expr(ExprKind),
    Stmt(StmtKind),
    Target(Target),
    Pattern(Pattern),
}

type Rest = Vec<DropNode>;

fn drop_expr(rest: &mut Rest, mut expr: Expr) {
    let kind = std::mem::replace(&mut expr.kind, ExprKind::None);
    if !kind.is_leaf() {
        rest.push(DropNode::Expr(kind));
    }
}

fn drop_exprs(rest: &mut Rest, exprs: impl IntoIterator<Item = Expr>) {
    for expr in exprs {
        drop_expr(rest, expr);
    }
}

fn drop_body(rest: &mut Rest, body: Vec<Stmt>) {
    for mut stmt in body {
        let kind = std::mem::replace(&mut stmt.kind, StmtKind::Pass);
        if !matches!(kind, StmtKind::Pass) {
            rest.push(DropNode::Stmt(kind));
        }
    }
}

fn drop_target(rest: &mut Rest, target: Target) {
    if !matches!(target, Target::Name(_)) {
        rest.push(DropNode::Target(target));
    }
}

fn drop_params(rest: &mut Rest, params: Params) {
    let all = params.positional.into_iter().chain(params.only_named);
    drop_exprs(rest, all.filter_map(|p| p.default));
}

fn drop_args(rest: &mut Rest, args: Vec<CallArg>) {
    for arg in args {
        let (CallArg::Positional(e)
        | CallArg::Starred(e)
        | CallArg::Keyword(_, e)
        | CallArg::KwStarred(e)) = arg;
        drop_expr(rest, e);
    }
}

fn drop_comprehensions(rest: &mut Rest, generators: Vec<Comprehension>) {
    for c in generators {
        drop_target(rest, c.target);
        drop_expr(rest, c.iter);
        drop_exprs(rest, c.ifs);
    }
}

fn drop_parts(rest: &mut Rest, parts: Vec<FStringPart>) {
    for part in parts {
        if let FStringPart::Formatted {
            expr, format_spec, ..
        } = part
        {
            drop_expr(rest, expr);
            drop_parts(rest, format_spec.unwrap_or_default());
        }
    }
}

impl ExprKind {
    fn is_leaf(&self) -> bool {
        matches!(
            self,
            Self::None
                | Self::Ellipsis
                | Self::Bool(_)
                | Self::Int(_)
                | Self::Big(_)
                | Self::Float(_)
                | Self::Str(_)
                | Self::Bytes(_)
                | Self::Name(_)
                | Self::Yield(None)
        )
    }

    fn take_apart(self, rest: &mut Rest) {
        // What has no parts has nothing to drop here.
        let mut this = self;
        match &mut this {
            Self::FString(parts) => drop_parts(rest, std::mem::take(parts)),
            Self::List(all) | Self::Tuple(all) | Self::Set(all) => {
                drop_exprs(rest, std::mem::take(all));
            }
            Self::Dict(entries) => {
                for (key, value) in std::mem::take(entries) {
                    drop_exprs(rest, key);
                    drop_expr(rest, value);
                }
            }
            Self::ListComp { elt, generators }
            | Self::SetComp { elt, generators }
            | Self::Generator { elt, generators } => {
                drop_expr(rest, elt.take());
                drop_comprehensions(rest, std::mem::take(generators));
            }
            Self::DictComp {
                key,
                value,
                generators,
            } => {
                drop_expr(rest, key.take());
                drop_expr(rest, value.take());
                drop_comprehensions(rest, std::mem::take(generators));
            }
            Self::Unary { operand: e, .. }
            | Self::Attribute { value: e, .. }
            | Self::Named { value: e, .. }
            | Self::Starred(e)
            | Self::Yield(Some(e))
            | Self::YieldFrom(e) => drop_expr(rest, e.take()),
            Self::Binary { left, right, .. } => {
                drop_expr(rest, left.take());
                drop_expr(rest, right.take());
            }
            Self::BoolOp { values, .. } => drop_exprs(rest, std::mem::take(values)),
            Self::Compare {
                left, comparators, ..
            } => {
                drop_expr(rest, left.take());
                drop_exprs(rest, std::mem::take(comparators));
            }
            Self::IfExp { test, body, orelse } => {
                drop_exprs(rest, [test.take(), body.take(), orelse.take()]);
            }
            Self::Lambda { params, body } => {
                drop_params(rest, std::mem::take(params));
                drop_expr(rest, body.take());
            }
            Self::Call { func, args } => {
                drop_expr(rest, func.take());
                drop_args(rest, std::mem::take(args));
            }
            Self::Subscript { value, index } => {
                drop_expr(rest, value.take());
                drop_expr(rest, index.take());
            }
            Self::Slice(parts) => {
                for part in parts.iter_mut().filter_map(Option::take) {
                    drop_expr(rest, *part);
                }
            }
            _ => {}
        }
    }
}

impl Expr {
    /// The expression, and `None` in its place.
    fn take(&mut self) -> Self {
        Self {
            line: self.line,
            kind: std::mem::replace(&mut self.kind, ExprKind::None),
        }
    }
}

impl StmtKind {
    fn take_apart(self, rest: &mut Rest) {
        let mut this = self;
        match &mut this {
            Self::FuncDef {
                params,
                decorators,
                body,
                ..
            } => {
                drop_params(rest, std::mem::take(params));
                drop_exprs(rest, std::mem::take(decorators));
                drop_body(rest, std::mem::take(body));
            }
            Self::ClassDef {
                args,
                decorators,
                body,
                ..
            } => {
                drop_args(rest, std::mem::take(args));
                drop_exprs(rest, std::mem::take(decorators));
                drop_body(rest, std::mem::take(body));
            }
            Self::Return(value) => drop_exprs(rest, value.take()),
            Self::Assign { targets, value } => {
                for target in std::mem::take(targets) {
                    drop_target(rest, target);
                }
                drop_expr(rest, value.take());
            }
            Self::Annotated { value, .. } => drop_exprs(rest, value.take()),
            Self::AugAssign { value, .. } => drop_expr(rest, value.take()),
            Self::If {
                test,
                body,
                elifs,
                orelse,
            } => {
                drop_expr(rest, test.take());
                drop_body(rest, std::mem::take(body));
                for (test, body) in std::mem::take(elifs) {
                    drop_expr(rest, test);
                    drop_body(rest, body);
                }
                drop_body(rest, std::mem::take(orelse));
            }
            Self::While { test, body, orelse } => {
                drop_expr(rest, test.take());
                drop_body(rest, std::mem::take(body));
                drop_body(rest, std::mem::take(orelse));
            }
            Self::For {
                iter, body, orelse, ..
            } => {
                drop_expr(rest, iter.take());
                drop_body(rest, std::mem::take(body));
                drop_body(rest, std::mem::take(orelse));
            }
            Self::Try {
                body,
                handlers,
                orelse,
                finalbody,
            } => {
                drop_body(rest, std::mem::take(body));
                for handler in std::mem::take(handlers) {
                    drop_exprs(rest, handler.exc_type);
                    drop_body(rest, handler.body);
                }
                drop_body(rest, std::mem::take(orelse));
                drop_body(rest, std::mem::take(finalbody));
            }
            Self::With { items, body } => {
                for (value, target) in std::mem::take(items) {
                    drop_expr(rest, value);
                    if let Some(target) = target {
                        drop_target(rest, target);
                    }
                }
                drop_body(rest, std::mem::take(body));
            }
            Self::Match { subject, cases } => {
                drop_expr(rest, subject.take());
                for case in std::mem::take(cases) {
                    rest.push(DropNode::Pattern(case.pattern));
                    drop_exprs(rest, case.guard);
                    drop_body(rest, case.body);
                }
            }
            Self::Raise { exc, cause } => {
                drop_exprs(rest, exc.take());
                drop_exprs(rest, cause.take());
            }
            Self::Assert { test, msg } => {
                drop_expr(rest, test.take());
                drop_exprs(rest, msg.take());
            }
            Self::Delete(targets) => {
                for target in std::mem::take(targets) {
                    drop_target(rest, target);
                }
            }
            Self::Expr(e) => drop_expr(rest, e.take()),
            _ => {}
        }
    }
}

fn drop_all(first: DropNode) {
    let mut rest = vec![first];
    while let Some(node) = rest.pop() {
        match node {
            DropNode::Expr(kind) => kind.take_apart(&mut rest),
            DropNode::Stmt(kind) => kind.take_apart(&mut rest),
            DropNode::Target(target) => match target {
                Target::Name(_) => {}
                Target::Attr { value, .. } => drop_expr(&mut rest, *value),
                Target::Subscript { value, index } => {
                    drop_expr(&mut rest, *value);
                    drop_expr(&mut rest, *index);
                }
                Target::Tuple(all) => rest.extend(all.into_iter().map(DropNode::Target)),
                Target::Starred(one) => rest.push(DropNode::Target(*one)),
            },
            DropNode::Pattern(pattern) => match pattern {
                Pattern::Any | Pattern::Name(_) | Pattern::Star(_) => {}
                Pattern::Value(e) | Pattern::Same(e) => drop_expr(&mut rest, e),
                Pattern::Sequence(all) | Pattern::Or(all) => {
                    rest.extend(all.into_iter().map(DropNode::Pattern));
                }
                Pattern::Mapping { entries, .. } => {
                    for (key, pattern) in entries {
                        drop_expr(&mut rest, key);
                        rest.push(DropNode::Pattern(pattern));
                    }
                }
                Pattern::Class {
                    class,
                    positional,
                    named,
                } => {
                    drop_expr(&mut rest, class);
                    let named = named.into_iter().map(|(_, p)| p);
                    rest.extend(positional.into_iter().chain(named).map(DropNode::Pattern));
                }
                Pattern::As(one, _) => rest.push(DropNode::Pattern(*one)),
            },
        }
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        if !self.kind.is_leaf() {
            let kind = std::mem::replace(&mut self.kind, ExprKind::None);
            drop_all(DropNode::Expr(kind));
        }
    }
}

impl Drop for Stmt {
    fn drop(&mut self) {
        if !matches!(self.kind, StmtKind::Pass) {
            let kind = std::mem::replace(&mut self.kind, StmtKind::Pass);
            drop_all(DropNode::Stmt(kind));
        }
    }
}
