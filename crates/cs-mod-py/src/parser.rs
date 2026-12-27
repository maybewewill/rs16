//! Recursive-descent Python 3 parser.

use crate::ast::{
    BinOp, BoolOp, CallArg, CmpOp, Comprehension, ExceptHandler, Expr, ExprKind, FStringPart,
    MatchCase, Param, Params, Pattern, Program, Stmt, StmtKind, Target, UnaryOp,
};
use crate::error::PyError;
use crate::lexer::{FPart, MAX_NESTING_DEPTH, Token, TokenKind, tokenize, tokenize_at};

type Parsed<T> = Result<T, PyError>;

/// The most signs, calls or attributes in one row: `a + b + c`, `a.b().c`.
const LONGEST_ROW: usize = 150;

pub fn parse_source(file: &str, src: &str) -> Parsed<Program> {
    let mut parser = Parser::new(file, tokenize(file, src)?, 0);
    parser.program()
}

struct Parser<'a> {
    file: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// For each function the parser is in, the line of its first `yield`.
    yields: Vec<Option<usize>>,
    with_yield: Vec<(String, usize)>,
}

fn binary_op(kind: &TokenKind) -> Option<(BinOp, u8)> {
    Some(match kind {
        TokenKind::Pipe => (BinOp::BitOr, 1),
        TokenKind::Caret => (BinOp::BitXor, 2),
        TokenKind::Amp => (BinOp::BitAnd, 3),
        TokenKind::LShift => (BinOp::LShift, 4),
        TokenKind::RShift => (BinOp::RShift, 4),
        TokenKind::Plus => (BinOp::Add, 5),
        TokenKind::Minus => (BinOp::Sub, 5),
        TokenKind::Star => (BinOp::Mul, 6),
        TokenKind::Slash => (BinOp::Div, 6),
        TokenKind::DoubleSlash => (BinOp::FloorDiv, 6),
        TokenKind::Percent => (BinOp::Mod, 6),
        TokenKind::At => (BinOp::MatMul, 6),
        _ => return None,
    })
}

fn augmented_op(kind: &TokenKind) -> Option<BinOp> {
    Some(match kind {
        TokenKind::PlusEq => BinOp::Add,
        TokenKind::MinusEq => BinOp::Sub,
        TokenKind::StarEq => BinOp::Mul,
        TokenKind::SlashEq => BinOp::Div,
        TokenKind::DoubleSlashEq => BinOp::FloorDiv,
        TokenKind::PercentEq => BinOp::Mod,
        TokenKind::DoubleStarEq => BinOp::Pow,
        TokenKind::AmpEq => BinOp::BitAnd,
        TokenKind::PipeEq => BinOp::BitOr,
        TokenKind::CaretEq => BinOp::BitXor,
        TokenKind::LShiftEq => BinOp::LShift,
        TokenKind::RShiftEq => BinOp::RShift,
        TokenKind::AtEq => BinOp::MatMul,
        _ => return None,
    })
}

/// What `expr` is, in the words of the errors of Python.
fn named(expr: &Expr) -> &'static str {
    match &expr.kind {
        ExprKind::None => "None",
        ExprKind::Bool(true) => "True",
        ExprKind::Bool(false) => "False",
        ExprKind::Ellipsis => "ellipsis",
        ExprKind::Int(_)
        | ExprKind::Big(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Bytes(_) => "literal",
        ExprKind::FString(_) => "f-string expression",
        ExprKind::Name(_) => "name",
        ExprKind::List(_) => "list",
        ExprKind::Tuple(_) => "tuple",
        ExprKind::Set(_) => "set display",
        ExprKind::Dict(_) => "dict literal",
        ExprKind::ListComp { .. } => "list comprehension",
        ExprKind::SetComp { .. } => "set comprehension",
        ExprKind::DictComp { .. } => "dict comprehension",
        ExprKind::Generator { .. } => "generator expression",
        ExprKind::Unary { .. } | ExprKind::Binary { .. } | ExprKind::BoolOp { .. } => "expression",
        ExprKind::Compare { .. } => "comparison",
        ExprKind::IfExp { .. } => "conditional expression",
        ExprKind::Lambda { .. } => "lambda",
        ExprKind::Call { .. } => "function call",
        ExprKind::Attribute { .. } => "attribute",
        ExprKind::Subscript { .. } => "subscript",
        ExprKind::Slice(_) => "slice",
        ExprKind::Named { .. } => "named expression",
        ExprKind::Starred(_) => "starred",
        ExprKind::Yield(_) | ExprKind::YieldFrom(_) => "yield expression",
    }
}

/// An annotation as a text, as far as annotations go.
fn written(expr: &Expr) -> String {
    let all = |items: &[Expr]| items.iter().map(written).collect::<Vec<_>>().join(", ");
    match &expr.kind {
        ExprKind::None => "None".to_string(),
        ExprKind::Ellipsis => "...".to_string(),
        ExprKind::Bool(true) => "True".to_string(),
        ExprKind::Bool(false) => "False".to_string(),
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Str(text) => text.clone(),
        ExprKind::Name(name) => name.clone(),
        ExprKind::Attribute { value, attr } => format!("{}.{attr}", written(value)),
        ExprKind::Subscript { value, index } => match &index.kind {
            ExprKind::Tuple(items) => format!("{}[{}]", written(value), all(items)),
            _ => format!("{}[{}]", written(value), written(index)),
        },
        ExprKind::List(items) => format!("[{}]", all(items)),
        ExprKind::Tuple(items) => format!("({})", all(items)),
        ExprKind::Binary {
            left,
            op: BinOp::BitOr,
            right,
        } => format!("{} | {}", written(left), written(right)),
        _ => "...".to_string(),
    }
}

/// Whether a decorator gives the function to the server: `@mod.timer(1)`, `@zone.on_enter`.
/// Python's own decorators may stand over a generator.
fn for_server(decorator: &Expr) -> bool {
    let mut at = decorator;
    loop {
        at = match &at.kind {
            ExprKind::Call { func, .. } => func,
            ExprKind::Attribute { value, attr } => {
                if matches!(attr.as_str(), "setter" | "getter" | "deleter" | "register") {
                    return false;
                }
                value
            }
            ExprKind::Name(name) => {
                return !matches!(
                    name.as_str(),
                    "staticmethod"
                        | "classmethod"
                        | "property"
                        | "contextmanager"
                        | "contextlib"
                        | "functools"
                        | "wraps"
                        | "lru_cache"
                        | "cache"
                        | "abstractmethod"
                        | "abc"
                        | "typing"
                        | "override"
                ) && !matches!(decorator.kind, ExprKind::Name(_));
            }
            _ => return false,
        };
    }
}

impl<'a> Parser<'a> {
    fn new(file: &'a str, tokens: Vec<Token>, depth: usize) -> Self {
        Self {
            file,
            tokens,
            pos: 0,
            depth,
            yields: Vec::new(),
            with_yield: Vec::new(),
        }
    }

    fn peek(&self) -> &Token {
        let at = self.pos.min(self.tokens.len() - 1);
        &self.tokens[at]
    }

    fn kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn kind_at(&self, offset: usize) -> &TokenKind {
        let at = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[at].kind
    }

    fn line(&self) -> usize {
        self.peek().line
    }

    fn bump(&mut self) -> TokenKind {
        let kind = self.kind().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        kind
    }

    fn is(&self, kind: &TokenKind) -> bool {
        self.kind() == kind
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        let there = self.is(kind);
        if there {
            self.bump();
        }
        there
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.kind(), TokenKind::Ident(name) if name == word)
    }

    fn err(&self, msg: impl Into<String>) -> PyError {
        let t = self.peek();
        PyError::syntax(self.file, t.line, t.col, msg)
    }

    fn err_on(&self, line: usize, msg: impl Into<String>) -> PyError {
        PyError::syntax(self.file, line, 1, msg)
    }

    fn unexpected(&self) -> PyError {
        match self.kind() {
            TokenKind::Indent => self.err("unexpected indent"),
            TokenKind::Async | TokenKind::Await => self.err(
                "`async` and `await` do not work here: a function does all its work at once. For \
                 what comes later use `mod.after(seconds, function)` or a `Scheduler`",
            ),
            kind => self.err(format!(
                "invalid syntax: {} was not expected here",
                kind.shown()
            )),
        }
    }

    fn expect(&mut self, kind: &TokenKind) -> Parsed<()> {
        if self.eat(kind) {
            return Ok(());
        }
        let found = self.kind().shown();
        Err(self.err(match kind {
            TokenKind::Colon if self.is(&TokenKind::Eq) => {
                "invalid syntax. Maybe you meant '==' or ':=' instead of '='?".to_string()
            }
            _ => format!("expected {}, but there is {found}", kind.shown()),
        }))
    }

    fn name(&mut self) -> Parsed<String> {
        if let TokenKind::Ident(name) = self.kind() {
            let name = name.clone();
            self.bump();
            return Ok(name);
        }
        Err(self.err(format!(
            "expected a name, but there is {}",
            self.kind().shown()
        )))
    }

    fn skip_newlines(&mut self) {
        while self.eat(&TokenKind::Newline) {}
    }

    fn deeper<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(self.err("too many levels of brackets, blocks or signs inside each other"));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn program(&mut self) -> Parsed<Program> {
        let mut body = Vec::new();
        self.skip_newlines();
        while !self.is(&TokenKind::Eof) {
            self.statement(&mut body)?;
            self.skip_newlines();
        }
        Ok(Program {
            body,
            with_yield: std::mem::take(&mut self.with_yield),
        })
    }

    /// The colon and what belongs to it. `after` is what the block is for, as Python says it.
    fn block(&mut self, after: &str, line: usize) -> Parsed<Vec<Stmt>> {
        self.expect(&TokenKind::Colon)?;
        self.deeper(|this| {
            let mut body = Vec::new();
            if !this.is(&TokenKind::Newline) {
                this.simple_line(&mut body)?;
                return Ok(body);
            }
            this.skip_newlines();
            if !this.eat(&TokenKind::Indent) {
                let why = format!("expected an indented block after {after} on line {line}");
                return Err(this.err(why));
            }
            this.skip_newlines();
            while !matches!(this.kind(), TokenKind::Dedent | TokenKind::Eof) {
                this.statement(&mut body)?;
                this.skip_newlines();
            }
            this.eat(&TokenKind::Dedent);
            Ok(body)
        })
    }

    fn statement(&mut self, out: &mut Vec<Stmt>) -> Parsed<()> {
        let line = self.line();
        let kind = match self.kind() {
            TokenKind::At => self.decorated()?,
            TokenKind::Def => self.function(Vec::new())?,
            TokenKind::Class => self.class(Vec::new())?,
            TokenKind::If => self.if_statement()?,
            TokenKind::While => self.while_statement()?,
            TokenKind::For => self.for_statement()?,
            TokenKind::Try => self.try_statement()?,
            TokenKind::With => self.with_statement()?,
            TokenKind::Indent | TokenKind::Async => return Err(self.unexpected()),
            TokenKind::Ident(word) if word == "match" => match self.match_statement()? {
                Some(kind) => kind,
                None => return self.simple_line(out),
            },
            _ => return self.simple_line(out),
        };
        out.push(Stmt { line, kind });
        Ok(())
    }

    fn simple_line(&mut self, out: &mut Vec<Stmt>) -> Parsed<()> {
        loop {
            let line = self.line();
            let kind = self.simple_statement()?;
            out.push(Stmt { line, kind });
            if !self.eat(&TokenKind::Semi) || self.at_end_of_line() {
                break;
            }
        }
        if self.eat(&TokenKind::Newline) || self.is(&TokenKind::Eof) {
            return Ok(());
        }
        // `print "x"`, which was right long ago.
        if let Some(Stmt {
            kind: StmtKind::Expr(e),
            ..
        }) = out.last()
            && let ExprKind::Name(name) = &e.kind
            && name == "print"
        {
            let why = "Missing parentheses in call to 'print'. Did you mean print(...)?";
            return Err(self.err(why));
        }
        Err(self.unexpected())
    }

    fn at_end_of_line(&self) -> bool {
        matches!(
            self.kind(),
            TokenKind::Newline | TokenKind::Semi | TokenKind::Eof | TokenKind::Dedent
        )
    }

    fn decorated(&mut self) -> Parsed<StmtKind> {
        let mut decorators = Vec::new();
        while self.eat(&TokenKind::At) {
            decorators.push(self.named_expr()?);
            if !self.eat(&TokenKind::Newline) {
                return Err(self.unexpected());
            }
            self.skip_newlines();
        }
        match self.kind() {
            TokenKind::Def => self.function(decorators),
            TokenKind::Class => self.class(decorators),
            TokenKind::Async => Err(self.unexpected()),
            _ => Err(self.err("a decorator needs a `def` or `class` in the next line")),
        }
    }

    /// `[T, U: int]` behind a name says nothing at run time.
    fn type_params(&mut self) -> Parsed<()> {
        if self.eat(&TokenKind::LBracket) {
            while !self.is(&TokenKind::RBracket) {
                let _ = self.eat(&TokenKind::Star) || self.eat(&TokenKind::DoubleStar);
                self.name()?;
                if self.eat(&TokenKind::Colon) || self.eat(&TokenKind::Eq) {
                    self.expr()?;
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket)?;
        }
        Ok(())
    }

    fn function(&mut self, decorators: Vec<Expr>) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::Def)?;
        let name = self.name()?;
        self.type_params()?;
        self.expect(&TokenKind::LParen)?;
        let params = self.params(&TokenKind::RParen)?;
        self.expect(&TokenKind::RParen)?;
        if self.eat(&TokenKind::Arrow) {
            self.expr()?;
        }
        self.yields.push(None);
        let body = self.block("function definition", line)?;
        if let Some(line) = self.yields.pop().flatten()
            && decorators.iter().any(for_server)
        {
            self.with_yield.push((name.clone(), line));
        }
        Ok(StmtKind::FuncDef {
            name,
            params,
            decorators,
            body,
        })
    }

    fn params(&mut self, end: &TokenKind) -> Parsed<Params> {
        let mut params = Params::default();
        let mut names: Vec<String> = Vec::new();
        let mut star = false;
        let mut bare = false;
        let annotated = end == &TokenKind::RParen;
        while !self.is(end) {
            if params.kwarg.is_some() {
                return Err(self.err("parameters cannot follow var-keyword parameter"));
            }
            if self.eat(&TokenKind::Slash) {
                if params.positional.is_empty() {
                    return Err(self.err("at least one parameter must precede /"));
                }
                if star || params.only_positional > 0 {
                    return Err(self.err("/ must be ahead of *"));
                }
                params.only_positional = params.positional.len();
            } else if self.is(&TokenKind::Star) && matches!(self.kind_at(1), TokenKind::Comma) {
                if star {
                    return Err(self.err("* may appear only once"));
                }
                self.bump();
                (star, bare) = (true, true);
            } else {
                let stars = match self.kind() {
                    TokenKind::Star => 1,
                    TokenKind::DoubleStar => 2,
                    _ => 0,
                };
                if stars > 0 {
                    self.bump();
                    if stars == 1 && star {
                        return Err(self.err("* may appear only once"));
                    }
                    if self.is(end) {
                        return Err(self.err("named parameters must follow bare *"));
                    }
                }
                let name = self.name()?;
                if names.contains(&name) {
                    let why = format!("duplicate parameter '{name}' in function definition");
                    return Err(self.err(why));
                }
                names.push(name.clone());
                if annotated && self.eat(&TokenKind::Colon) {
                    self.eat(&TokenKind::Star);
                    self.expr()?;
                }
                match stars {
                    1 => {
                        params.vararg = Some(name);
                        star = true;
                    }
                    2 => params.kwarg = Some(name),
                    _ => {
                        let default = match self.eat(&TokenKind::Eq) {
                            true => Some(self.expr()?),
                            false => None,
                        };
                        let after = params
                            .positional
                            .last()
                            .is_some_and(|p| p.default.is_some());
                        if !star && default.is_none() && after {
                            let why =
                                "parameter without a default follows parameter with a default";
                            return Err(self.err(why));
                        }
                        let param = Param { name, default };
                        match star {
                            true => params.only_named.push(param),
                            false => params.positional.push(param),
                        }
                    }
                }
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        if bare && params.only_named.is_empty() {
            return Err(self.err("named parameters must follow bare *"));
        }
        Ok(params)
    }

    fn class(&mut self, decorators: Vec<Expr>) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::Class)?;
        let name = self.name()?;
        self.type_params()?;
        let args = match self.eat(&TokenKind::LParen) {
            true => self.call_args()?,
            false => Vec::new(),
        };
        let body = self.block("class definition", line)?;
        Ok(StmtKind::ClassDef {
            name,
            args,
            decorators,
            body,
        })
    }

    fn else_block(&mut self, of: &str) -> Parsed<Vec<Stmt>> {
        self.skip_newlines();
        let line = self.line();
        match self.eat(&TokenKind::Else) {
            true => self.block(of, line),
            false => Ok(Vec::new()),
        }
    }

    fn if_statement(&mut self) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::If)?;
        let test = self.named_expr()?;
        let body = self.block("'if' statement", line)?;
        let mut elifs = Vec::new();
        self.skip_newlines();
        while self.is(&TokenKind::Elif) {
            let line = self.line();
            self.bump();
            let test = self.named_expr()?;
            elifs.push((test, self.block("'elif' statement", line)?));
            self.skip_newlines();
        }
        Ok(StmtKind::If {
            test,
            body,
            elifs,
            orelse: self.else_block("'else' statement")?,
        })
    }

    fn while_statement(&mut self) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::While)?;
        Ok(StmtKind::While {
            test: self.named_expr()?,
            body: self.block("'while' statement", line)?,
            orelse: self.else_block("'else' statement")?,
        })
    }

    fn for_statement(&mut self) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::For)?;
        let target = self.loop_target()?;
        self.expect(&TokenKind::In)?;
        Ok(StmtKind::For {
            target,
            iter: self.exprs()?,
            body: self.block("'for' statement", line)?,
            orelse: self.else_block("'else' statement")?,
        })
    }

    fn try_statement(&mut self) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::Try)?;
        let body = self.block("'try' statement", line)?;
        let mut handlers: Vec<ExceptHandler> = Vec::new();
        self.skip_newlines();
        while self.is(&TokenKind::Except) {
            let line = self.line();
            self.bump();
            if self.is(&TokenKind::Star) {
                return Err(self.err("`except*` is not supported here: use `except`"));
            }
            if handlers.last().is_some_and(|h| h.exc_type.is_none()) {
                return Err(self.err("default 'except:' must be last"));
            }
            let mut handler = ExceptHandler {
                exc_type: None,
                name: None,
                body: Vec::new(),
                line,
            };
            if !self.is(&TokenKind::Colon) {
                handler.exc_type = Some(self.expr()?);
                if self.is(&TokenKind::Comma) {
                    return Err(self.err("multiple exception types must be parenthesized"));
                }
                if self.eat(&TokenKind::As) {
                    handler.name = Some(self.name()?);
                }
            }
            handler.body = self.block("'except' statement", line)?;
            handlers.push(handler);
            self.skip_newlines();
        }
        let orelse = match handlers.is_empty() {
            true => Vec::new(),
            false => self.else_block("'else' statement")?,
        };
        self.skip_newlines();
        let line = self.line();
        let ends = self.eat(&TokenKind::Finally);
        let finalbody = match ends {
            true => self.block("'finally' statement", line)?,
            false => Vec::new(),
        };
        if handlers.is_empty() && !ends {
            return Err(self.err("expected 'except' or 'finally' block"));
        }
        Ok(StmtKind::Try {
            body,
            handlers,
            orelse,
            finalbody,
        })
    }

    fn with_statement(&mut self) -> Parsed<StmtKind> {
        let line = self.line();
        self.expect(&TokenKind::With)?;
        // `with (a as b, c as d):` or a value in brackets: look for the one, then for the other.
        let start = self.pos;
        if self.eat(&TokenKind::LParen)
            && let Ok(items) = self.with_items(true)
            && self.eat(&TokenKind::RParen)
            && self.is(&TokenKind::Colon)
        {
            let body = self.block("'with' statement", line)?;
            return Ok(StmtKind::With { items, body });
        }
        self.pos = start;
        let items = self.with_items(false)?;
        let body = self.block("'with' statement", line)?;
        Ok(StmtKind::With { items, body })
    }

    fn with_items(&mut self, brackets: bool) -> Parsed<Vec<(Expr, Option<Target>)>> {
        let mut items = Vec::new();
        loop {
            let value = self.expr()?;
            let target = match self.eat(&TokenKind::As) {
                true => {
                    let target = self.postfix()?;
                    Some(self.target(target, "assign to")?)
                }
                false => None,
            };
            items.push((value, target));
            if !self.eat(&TokenKind::Comma) || (brackets && self.is(&TokenKind::RParen)) {
                return Ok(items);
            }
        }
    }

    /// `None`: `match` is a plain name here.
    fn match_statement(&mut self) -> Parsed<Option<StmtKind>> {
        let start = self.pos;
        let line = self.line();
        self.bump();
        let subject = self.exprs();
        let yes = self.is(&TokenKind::Colon)
            && matches!(self.kind_at(1), TokenKind::Newline)
            && matches!(self.kind_at(2), TokenKind::Indent)
            && matches!(self.kind_at(3), TokenKind::Ident(word) if word == "case");
        let (Ok(subject), true) = (subject, yes) else {
            self.pos = start;
            return Ok(None);
        };
        for _ in 0..3 {
            self.bump();
        }
        let cases = self.deeper(|this| {
            let mut cases = Vec::new();
            this.skip_newlines();
            while !matches!(this.kind(), TokenKind::Dedent | TokenKind::Eof) {
                if !this.is_word("case") {
                    return Err(this.err("expected 'case'"));
                }
                let line = this.line();
                this.bump();
                let pattern = this.open_pattern()?;
                let guard = match this.eat(&TokenKind::If) {
                    true => Some(this.named_expr()?),
                    false => None,
                };
                cases.push(MatchCase {
                    line,
                    pattern,
                    guard,
                    body: this.block("'case' statement", line)?,
                });
                this.skip_newlines();
            }
            this.eat(&TokenKind::Dedent);
            Ok(cases)
        })?;
        if cases.is_empty() {
            let why = format!("expected an indented block after 'match' statement on line {line}");
            return Err(self.err(why));
        }
        Ok(Some(StmtKind::Match { subject, cases }))
    }

    /// A pattern after `case`, which may be a row without brackets.
    fn open_pattern(&mut self) -> Parsed<Pattern> {
        let first = self.star_pattern()?;
        if !self.is(&TokenKind::Comma) {
            return match first {
                Pattern::Star(_) => Err(self.err("a starred pattern needs a row: `case [*rest]`")),
                pattern => Ok(pattern),
            };
        }
        let mut all = vec![first];
        while self.eat(&TokenKind::Comma) {
            if matches!(self.kind(), TokenKind::Colon | TokenKind::If) {
                break;
            }
            all.push(self.star_pattern()?);
        }
        self.sequence(all)
    }

    fn sequence(&self, all: Vec<Pattern>) -> Parsed<Pattern> {
        if all.iter().filter(|p| matches!(p, Pattern::Star(_))).count() > 1 {
            return Err(self.err("multiple starred expressions in sequence pattern"));
        }
        Ok(Pattern::Sequence(all))
    }

    fn star_pattern(&mut self) -> Parsed<Pattern> {
        if self.eat(&TokenKind::Star) {
            let name = self.name()?;
            return Ok(Pattern::Star((name != "_").then_some(name)));
        }
        self.pattern()
    }

    fn pattern(&mut self) -> Parsed<Pattern> {
        self.deeper(|this| {
            let first = this.closed_pattern()?;
            let mut pattern = first;
            if this.is(&TokenKind::Pipe) {
                let mut all = vec![pattern];
                while this.eat(&TokenKind::Pipe) {
                    all.push(this.closed_pattern()?);
                }
                pattern = Pattern::Or(all);
            }
            if this.eat(&TokenKind::As) {
                let name = this.name()?;
                if name == "_" {
                    return Err(this.err("cannot use '_' as a target"));
                }
                pattern = Pattern::As(Box::new(pattern), name);
            }
            Ok(pattern)
        })
    }

    fn closed_pattern(&mut self) -> Parsed<Pattern> {
        let line = self.line();
        match self.kind() {
            TokenKind::None | TokenKind::True | TokenKind::False => Ok(Pattern::Same(self.atom()?)),
            TokenKind::Int(_)
            | TokenKind::Big(_)
            | TokenKind::Float(_)
            | TokenKind::Str(_)
            | TokenKind::Bytes(_)
            | TokenKind::Minus => {
                let neg = self.eat(&TokenKind::Minus);
                let operand = self.atom()?;
                let value = match neg {
                    true => Expr {
                        line,
                        kind: ExprKind::Unary {
                            op: UnaryOp::Neg,
                            operand: Box::new(operand),
                        },
                    },
                    false => operand,
                };
                Ok(Pattern::Value(value))
            }
            TokenKind::FStr(_) => {
                Err(self.err("patterns may only match literals and attribute lookups"))
            }
            TokenKind::LParen | TokenKind::LBracket => {
                let round = self.bump() == TokenKind::LParen;
                let end = if round {
                    TokenKind::RParen
                } else {
                    TokenKind::RBracket
                };
                let mut all = Vec::new();
                let mut comma = false;
                while !self.is(&end) {
                    all.push(self.star_pattern()?);
                    comma = self.eat(&TokenKind::Comma);
                    if !comma {
                        break;
                    }
                }
                self.expect(&end)?;
                match <[Pattern; 1]>::try_from(all) {
                    Ok([Pattern::Star(name)]) => Ok(Pattern::Sequence(vec![Pattern::Star(name)])),
                    Ok([one]) if round && !comma => Ok(one),
                    Ok(one) => Ok(Pattern::Sequence(one.into())),
                    Err(all) => self.sequence(all),
                }
            }
            TokenKind::LBrace => {
                self.bump();
                let (mut entries, mut rest) = (Vec::new(), None);
                while !self.is(&TokenKind::RBrace) {
                    if self.eat(&TokenKind::DoubleStar) {
                        rest = Some(self.name()?);
                    } else {
                        let key = match self.closed_pattern()? {
                            Pattern::Value(key) | Pattern::Same(key) => key,
                            _ => {
                                let why = "mapping pattern keys may only match literals and \
                                           attribute lookups";
                                return Err(self.err(why));
                            }
                        };
                        self.expect(&TokenKind::Colon)?;
                        entries.push((key, self.pattern()?));
                    }
                    if !self.eat(&TokenKind::Comma) || rest.is_some() {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                Ok(Pattern::Mapping { entries, rest })
            }
            TokenKind::Ident(_) => {
                let name = self.name()?;
                let dotted = self.is(&TokenKind::Dot);
                if !dotted && !self.is(&TokenKind::LParen) {
                    return Ok(match name == "_" {
                        true => Pattern::Any,
                        false => Pattern::Name(name),
                    });
                }
                let mut class = Expr {
                    line,
                    kind: ExprKind::Name(name),
                };
                while self.eat(&TokenKind::Dot) {
                    let attr = self.name()?;
                    class = Expr {
                        line,
                        kind: ExprKind::Attribute {
                            value: Box::new(class),
                            attr,
                        },
                    };
                }
                if !self.eat(&TokenKind::LParen) {
                    return Ok(Pattern::Value(class));
                }
                let (mut positional, mut named) = (Vec::new(), Vec::new());
                while !self.is(&TokenKind::RParen) {
                    if matches!(self.kind_at(1), TokenKind::Eq) {
                        let name = self.name()?;
                        self.bump();
                        named.push((name, self.pattern()?));
                    } else if named.is_empty() {
                        positional.push(self.pattern()?);
                    } else {
                        return Err(self.err("positional patterns follow keyword patterns"));
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen)?;
                Ok(Pattern::Class {
                    class,
                    positional,
                    named,
                })
            }
            _ => Err(self.unexpected()),
        }
    }

    fn simple_statement(&mut self) -> Parsed<StmtKind> {
        match self.kind() {
            TokenKind::Pass => {
                self.bump();
                Ok(StmtKind::Pass)
            }
            TokenKind::Break => {
                self.bump();
                Ok(StmtKind::Break)
            }
            TokenKind::Continue => {
                self.bump();
                Ok(StmtKind::Continue)
            }
            TokenKind::Return => {
                self.bump();
                Ok(StmtKind::Return(match self.at_end_of_line() {
                    true => None,
                    false => Some(self.exprs()?),
                }))
            }
            TokenKind::Raise => {
                self.bump();
                let exc = match self.at_end_of_line() {
                    true => None,
                    false => Some(self.expr()?),
                };
                let cause = match exc.is_some() && self.eat(&TokenKind::From) {
                    true => Some(self.expr()?),
                    false => None,
                };
                Ok(StmtKind::Raise { exc, cause })
            }
            TokenKind::Assert => {
                self.bump();
                let test = self.expr()?;
                let msg = match self.eat(&TokenKind::Comma) {
                    true => Some(self.expr()?),
                    false => None,
                };
                Ok(StmtKind::Assert { test, msg })
            }
            TokenKind::Del => {
                self.bump();
                let mut targets = Vec::new();
                loop {
                    let value = self.postfix()?;
                    targets.push(self.target(value, "delete")?);
                    if !self.eat(&TokenKind::Comma) || self.at_end_of_line() {
                        return Ok(StmtKind::Delete(targets));
                    }
                }
            }
            TokenKind::Global | TokenKind::Nonlocal => {
                let global = self.bump() == TokenKind::Global;
                let mut names = vec![self.name()?];
                while self.eat(&TokenKind::Comma) {
                    names.push(self.name()?);
                }
                Ok(match global {
                    true => StmtKind::Global(names),
                    false => StmtKind::Nonlocal(names),
                })
            }
            TokenKind::Import => self.import(),
            TokenKind::From => self.import_from(),
            // `type Name = ...`
            TokenKind::Ident(word)
                if word == "type"
                    && matches!(self.kind_at(1), TokenKind::Ident(_))
                    && matches!(self.kind_at(2), TokenKind::Eq | TokenKind::LBracket) =>
            {
                let line = self.line();
                self.bump();
                let name = self.name()?;
                self.type_params()?;
                self.expect(&TokenKind::Eq)?;
                let value = self.expr()?;
                Ok(StmtKind::Assign {
                    targets: vec![Target::Name(name)],
                    value: Expr {
                        line,
                        kind: ExprKind::Str(written(&value)),
                    },
                })
            }
            _ => self.assignment(),
        }
    }

    fn dotted_name(&mut self) -> Parsed<String> {
        let mut name = self.name()?;
        while self.eat(&TokenKind::Dot) {
            name.push('.');
            name.push_str(&self.name()?);
        }
        Ok(name)
    }

    fn alias(&mut self) -> Parsed<Option<String>> {
        match self.eat(&TokenKind::As) {
            true => self.name().map(Some),
            false => Ok(None),
        }
    }

    fn import(&mut self) -> Parsed<StmtKind> {
        self.bump();
        let mut names = Vec::new();
        loop {
            let module = self.dotted_name()?;
            names.push((module, self.alias()?));
            if !self.eat(&TokenKind::Comma) {
                return Ok(StmtKind::Import(names));
            }
        }
    }

    fn import_from(&mut self) -> Parsed<StmtKind> {
        self.bump();
        if matches!(self.kind(), TokenKind::Dot | TokenKind::Ellipsis) {
            let why = "a plugin is one file: it cannot import other files beside it";
            return Err(self.err(why));
        }
        let module = self.dotted_name()?;
        self.expect(&TokenKind::Import)?;
        let mut names = Vec::new();
        if self.eat(&TokenKind::Star) {
            return Ok(StmtKind::FromImport {
                module,
                names,
                star: true,
            });
        }
        let brackets = self.eat(&TokenKind::LParen);
        loop {
            let name = self.name()?;
            names.push((name, self.alias()?));
            if !self.eat(&TokenKind::Comma) || (brackets && self.is(&TokenKind::RParen)) {
                break;
            }
            if !brackets && self.at_end_of_line() {
                let why = "trailing comma not allowed without surrounding parentheses";
                return Err(self.err(why));
            }
        }
        if brackets {
            self.expect(&TokenKind::RParen)?;
        }
        Ok(StmtKind::FromImport {
            module,
            names,
            star: false,
        })
    }

    fn assignment(&mut self) -> Parsed<StmtKind> {
        let brackets = self.is(&TokenKind::LParen);
        let first = self.exprs()?;
        if self.is(&TokenKind::ColonEq) {
            return Err(self.err("invalid syntax: use `=` here, or put brackets around it"));
        }
        if self.is(&TokenKind::Colon) {
            let why = match &first.kind {
                ExprKind::List(_) => "only single target (not list) can be annotated",
                ExprKind::Tuple(_) => "only single target (not tuple) can be annotated",
                ExprKind::Name(_) | ExprKind::Attribute { .. } | ExprKind::Subscript { .. } => "",
                _ => "illegal target for annotation",
            };
            if !why.is_empty() {
                return Err(self.err(why));
            }
            self.bump();
            let annotation = written(&self.expr()?);
            let mut target = self.target(first, "assign to")?;
            if let (Target::Name(name), true) = (&target, brackets) {
                // `(x): int` says nothing about a variable `x`.
                target = Target::Name(name.clone());
            }
            let value = match self.eat(&TokenKind::Eq) {
                true => Some(self.assigned()?),
                false => None,
            };
            return Ok(StmtKind::Annotated {
                target,
                annotation,
                value,
            });
        }
        if let Some(op) = augmented_op(self.kind()) {
            if !matches!(
                first.kind,
                ExprKind::Name(_) | ExprKind::Attribute { .. } | ExprKind::Subscript { .. }
            ) {
                let what = named(&first);
                let why = format!("'{what}' is an illegal expression for augmented assignment");
                return Err(self.err(why));
            }
            self.bump();
            let value = self.assigned()?;
            let target = self.target(first, "assign to")?;
            return Ok(StmtKind::AugAssign { target, op, value });
        }
        if !self.is(&TokenKind::Eq) {
            return Ok(StmtKind::Expr(first));
        }
        let mut targets = Vec::new();
        let mut value = first;
        while self.eat(&TokenKind::Eq) {
            let next = self.assigned()?;
            targets.push(self.target(std::mem::replace(&mut value, next), "assign to")?);
        }
        if let [Target::Starred(_)] = &targets[..] {
            return Err(self.err("starred assignment target must be in a list or tuple"));
        }
        if matches!(value.kind, ExprKind::Starred(_)) {
            return Err(self.err("can't use starred expression here"));
        }
        Ok(StmtKind::Assign { targets, value })
    }

    /// What stands behind a `=`.
    fn assigned(&mut self) -> Parsed<Expr> {
        if self.at_end_of_line() {
            return Err(self.err("invalid syntax: there is nothing behind the `=`"));
        }
        self.exprs()
    }

    /// The place that `expr` names. `doing` is what it is needed for: `assign to` or `delete`.
    fn target(&self, mut expr: Expr, doing: &str) -> Parsed<Target> {
        let line = expr.line;
        let what = named(&expr);
        match std::mem::replace(&mut expr.kind, ExprKind::None) {
            ExprKind::Name(name) => Ok(Target::Name(name)),
            ExprKind::Attribute { value, attr } => Ok(Target::Attr { value, attr }),
            ExprKind::Subscript { value, index } => Ok(Target::Subscript { value, index }),
            ExprKind::Tuple(items) | ExprKind::List(items) => {
                let stars = items
                    .iter()
                    .filter(|e| matches!(e.kind, ExprKind::Starred(_)));
                if stars.count() > 1 {
                    return Err(self.err_on(line, "multiple starred expressions in assignment"));
                }
                let targets = items.into_iter().map(|e| self.target(e, doing));
                Ok(Target::Tuple(targets.collect::<Parsed<_>>()?))
            }
            ExprKind::Starred(inner) if doing != "delete" => {
                Ok(Target::Starred(Box::new(self.target(*inner, doing)?)))
            }
            _ => {
                let hint = match (what, doing) {
                    ("None" | "True" | "False" | "ellipsis", _) | (_, "delete") => "",
                    _ => " here. Maybe you meant '==' instead of '='?",
                };
                Err(self.err_on(line, format!("cannot {doing} {what}{hint}")))
            }
        }
    }

    /// The names of a `for`, up to its `in`.
    fn loop_target(&mut self) -> Parsed<Target> {
        let line = self.line();
        let mut items = Vec::new();
        let mut row = false;
        loop {
            let star = self.eat(&TokenKind::Star);
            let one = self.postfix()?;
            items.push(match star {
                true => Expr {
                    line,
                    kind: ExprKind::Starred(Box::new(one)),
                },
                false => one,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            row = true;
            if self.is(&TokenKind::In) {
                break;
            }
        }
        let whole = match row {
            false => items.remove(0),
            true => Expr {
                line,
                kind: ExprKind::Tuple(items),
            },
        };
        self.target(whole, "assign to")
    }

    /// One value or a row of them without brackets.
    fn exprs(&mut self) -> Parsed<Expr> {
        let line = self.line();
        let first = self.star_expr()?;
        if !self.is(&TokenKind::Comma) {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(&TokenKind::Comma) {
            if self.at_end_of_line()
                || matches!(
                    self.kind(),
                    TokenKind::Eq
                        | TokenKind::Colon
                        | TokenKind::RParen
                        | TokenKind::RBracket
                        | TokenKind::RBrace
                )
            {
                break;
            }
            items.push(self.star_expr()?);
        }
        Ok(Expr {
            line,
            kind: ExprKind::Tuple(items),
        })
    }

    fn star_expr(&mut self) -> Parsed<Expr> {
        let line = self.line();
        if self.eat(&TokenKind::Star) {
            let value = self.deeper(|this| this.binary(1))?;
            return Ok(Expr {
                line,
                kind: ExprKind::Starred(Box::new(value)),
            });
        }
        if self.is(&TokenKind::Yield) {
            return self.yield_expr();
        }
        self.expr()
    }

    fn yield_expr(&mut self) -> Parsed<Expr> {
        let line = self.line();
        self.bump();
        if let Some(first) = self.yields.last_mut() {
            first.get_or_insert(line);
        }
        let kind = if self.eat(&TokenKind::From) {
            ExprKind::YieldFrom(Box::new(self.deeper(Self::expr)?))
        } else if self.at_end_of_line()
            || matches!(
                self.kind(),
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace | TokenKind::Eq
            )
        {
            ExprKind::Yield(None)
        } else {
            ExprKind::Yield(Some(Box::new(self.deeper(Self::exprs)?)))
        };
        Ok(Expr { line, kind })
    }

    /// An expression, or `name := value`.
    fn named_expr(&mut self) -> Parsed<Expr> {
        if let TokenKind::Ident(name) = self.kind()
            && matches!(self.kind_at(1), TokenKind::ColonEq)
        {
            let (target, line) = (name.clone(), self.line());
            self.bump();
            self.bump();
            let value = self.deeper(Self::expr)?;
            return Ok(Expr {
                line,
                kind: ExprKind::Named {
                    target,
                    value: Box::new(value),
                },
            });
        }
        let value = self.expr()?;
        if self.is(&TokenKind::Eq) {
            let why = "invalid syntax. Maybe you meant '==' or ':=' instead of '='?";
            return Err(self.err(why));
        }
        Ok(value)
    }

    fn expr(&mut self) -> Parsed<Expr> {
        let line = self.line();
        if self.is(&TokenKind::Lambda) {
            return self.deeper(|this| {
                this.bump();
                let params = this.params(&TokenKind::Colon)?;
                this.expect(&TokenKind::Colon)?;
                this.yields.push(None);
                let body = this.expr()?;
                this.yields.pop();
                Ok(Expr {
                    line,
                    kind: ExprKind::Lambda {
                        params,
                        body: Box::new(body),
                    },
                })
            });
        }
        let body = self.bool_expr(BoolOp::Or)?;
        if !self.eat(&TokenKind::If) {
            return Ok(body);
        }
        self.deeper(|this| {
            let test = this.bool_expr(BoolOp::Or)?;
            if !this.eat(&TokenKind::Else) {
                return Err(this.err("expected 'else' after 'if' expression"));
            }
            let orelse = this.expr()?;
            Ok(Expr {
                line,
                kind: ExprKind::IfExp {
                    test: Box::new(test),
                    body: Box::new(body),
                    orelse: Box::new(orelse),
                },
            })
        })
    }

    fn bool_expr(&mut self, op: BoolOp) -> Parsed<Expr> {
        let line = self.line();
        let sign = match op {
            BoolOp::Or => TokenKind::Or,
            BoolOp::And => TokenKind::And,
        };
        let part = |this: &mut Self| match op {
            BoolOp::Or => this.bool_expr(BoolOp::And),
            BoolOp::And => this.not_expr(),
        };
        let first = part(self)?;
        if !self.is(&sign) {
            return Ok(first);
        }
        let mut values = vec![first];
        while self.eat(&sign) {
            values.push(part(self)?);
        }
        Ok(Expr {
            line,
            kind: ExprKind::BoolOp { op, values },
        })
    }

    fn not_expr(&mut self) -> Parsed<Expr> {
        let line = self.line();
        if self.eat(&TokenKind::Not) {
            let operand = self.deeper(Self::not_expr)?;
            return Ok(Expr {
                line,
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                },
            });
        }
        let left = self.binary(1)?;
        let (mut ops, mut comparators) = (Vec::new(), Vec::new());
        while let Some(op) = self.comparison() {
            ops.push(op);
            comparators.push(self.binary(1)?);
        }
        if ops.is_empty() {
            return Ok(left);
        }
        Ok(Expr {
            line,
            kind: ExprKind::Compare {
                left: Box::new(left),
                ops,
                comparators,
            },
        })
    }

    fn comparison(&mut self) -> Option<CmpOp> {
        let op = match self.kind() {
            TokenKind::EqEq => CmpOp::Eq,
            TokenKind::NotEq => CmpOp::NotEq,
            TokenKind::Lt => CmpOp::Lt,
            TokenKind::LtEq => CmpOp::LtE,
            TokenKind::Gt => CmpOp::Gt,
            TokenKind::GtEq => CmpOp::GtE,
            TokenKind::In => CmpOp::In,
            TokenKind::Not if matches!(self.kind_at(1), TokenKind::In) => CmpOp::NotIn,
            TokenKind::Is if matches!(self.kind_at(1), TokenKind::Not) => CmpOp::IsNot,
            TokenKind::Is => CmpOp::Is,
            _ => return None,
        };
        self.bump();
        if matches!(op, CmpOp::NotIn | CmpOp::IsNot) {
            self.bump();
        }
        Some(op)
    }

    /// Signs that bind at least as tightly as `least`.
    fn binary(&mut self, least: u8) -> Parsed<Expr> {
        let line = self.line();
        let mut left = self.unary()?;
        let mut row = 0;
        while let Some((op, tight)) = binary_op(self.kind()).filter(|(_, tight)| *tight >= least) {
            row += 1;
            if row > LONGEST_ROW {
                return Err(
                    self.err("this expression is too long: put a part of it into a variable")
                );
            }
            self.bump();
            let right = self.binary(tight + 1)?;
            left = Expr {
                line,
                kind: ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Parsed<Expr> {
        let line = self.line();
        let op = match self.kind() {
            TokenKind::Minus => UnaryOp::Neg,
            TokenKind::Plus => UnaryOp::Pos,
            TokenKind::Tilde => UnaryOp::BitNot,
            _ => {
                let base = self.postfix()?;
                if !self.eat(&TokenKind::DoubleStar) {
                    return Ok(base);
                }
                let right = self.deeper(Self::unary)?;
                return Ok(Expr {
                    line,
                    kind: ExprKind::Binary {
                        left: Box::new(base),
                        op: BinOp::Pow,
                        right: Box::new(right),
                    },
                });
            }
        };
        self.bump();
        let operand = self.deeper(Self::unary)?;
        Ok(Expr {
            line,
            kind: ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
        })
    }

    fn postfix(&mut self) -> Parsed<Expr> {
        let mut value = self.atom()?;
        let mut row = 0;
        loop {
            let line = self.line();
            let kind = match self.kind() {
                TokenKind::Dot => {
                    self.bump();
                    ExprKind::Attribute {
                        attr: self.name()?,
                        value: Box::new(value),
                    }
                }
                TokenKind::LParen => {
                    self.bump();
                    ExprKind::Call {
                        args: self.deeper(Self::call_args)?,
                        func: Box::new(value),
                    }
                }
                TokenKind::LBracket => {
                    self.bump();
                    ExprKind::Subscript {
                        index: Box::new(self.deeper(Self::index)?),
                        value: Box::new(value),
                    }
                }
                _ => return Ok(value),
            };
            row += 1;
            if row > LONGEST_ROW {
                return Err(
                    self.err("this expression is too long: put a part of it into a variable")
                );
            }
            value = Expr { line, kind };
        }
    }

    /// The arguments up to and with the closing bracket.
    fn call_args(&mut self) -> Parsed<Vec<CallArg>> {
        let mut args = Vec::new();
        let mut names: Vec<String> = Vec::new();
        let mut unpacked = false;
        while !self.is(&TokenKind::RParen) {
            let line = self.line();
            if self.eat(&TokenKind::DoubleStar) {
                unpacked = true;
                args.push(CallArg::KwStarred(self.expr()?));
            } else if self.eat(&TokenKind::Star) {
                if unpacked {
                    let why = "iterable argument unpacking follows keyword argument unpacking";
                    return Err(self.err(why));
                }
                args.push(CallArg::Starred(self.expr()?));
            } else if let (TokenKind::Ident(name), TokenKind::Eq) = (self.kind(), self.kind_at(1)) {
                let name = name.clone();
                self.bump();
                self.bump();
                if names.contains(&name) {
                    return Err(self.err(format!("keyword argument repeated: {name}")));
                }
                names.push(name.clone());
                args.push(CallArg::Keyword(name, self.expr()?));
            } else {
                let value = self.named_expr()?;
                if self.is(&TokenKind::For) {
                    let generators = self.comprehensions()?;
                    if !args.is_empty() || !self.is(&TokenKind::RParen) {
                        return Err(self.err("Generator expression must be parenthesized"));
                    }
                    let elt = Box::new(value);
                    args.push(CallArg::Positional(Expr {
                        line,
                        kind: ExprKind::Generator { elt, generators },
                    }));
                    break;
                }
                if unpacked {
                    return Err(self.err("positional argument follows keyword argument unpacking"));
                }
                if !names.is_empty() {
                    return Err(self.err("positional argument follows keyword argument"));
                }
                args.push(CallArg::Positional(value));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.close(&TokenKind::RParen)?;
        Ok(args)
    }

    /// The closing bracket of a row, in which a comma may be missing.
    fn close(&mut self, end: &TokenKind) -> Parsed<()> {
        if self.eat(end) {
            return Ok(());
        }
        let starts = matches!(
            self.kind(),
            TokenKind::Ident(_)
                | TokenKind::Int(_)
                | TokenKind::Float(_)
                | TokenKind::Str(_)
                | TokenKind::FStr(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::None
                | TokenKind::LBrace
        );
        Err(match starts {
            true => self.err("invalid syntax. Perhaps you forgot a comma?"),
            false => self.unexpected(),
        })
    }

    fn index(&mut self) -> Parsed<Expr> {
        let line = self.line();
        if self.is(&TokenKind::RBracket) {
            return Err(self.err("invalid syntax: there is nothing between the brackets"));
        }
        let first = self.slice()?;
        if self.eat(&TokenKind::RBracket) {
            if matches!(first.kind, ExprKind::Starred(_)) {
                return Ok(Expr {
                    line,
                    kind: ExprKind::Tuple(vec![first]),
                });
            }
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(&TokenKind::Comma) && !self.is(&TokenKind::RBracket) {
            items.push(self.slice()?);
        }
        self.close(&TokenKind::RBracket)?;
        Ok(Expr {
            line,
            kind: ExprKind::Tuple(items),
        })
    }

    fn slice(&mut self) -> Parsed<Expr> {
        let line = self.line();
        let mut parts = [None, None, None];
        let mut at = 0;
        if self.is(&TokenKind::Star) {
            return self.star_expr();
        }
        if !self.is(&TokenKind::Colon) {
            let value = self.named_expr()?;
            if !self.is(&TokenKind::Colon) {
                return Ok(value);
            }
            parts[0] = Some(Box::new(value));
        }
        while self.eat(&TokenKind::Colon) {
            at += 1;
            if at > 2 {
                return Err(self.err("invalid syntax: a slice has at most three parts"));
            }
            let empty = matches!(
                self.kind(),
                TokenKind::Colon | TokenKind::Comma | TokenKind::RBracket
            );
            if !empty {
                parts[at] = Some(Box::new(self.expr()?));
            }
        }
        Ok(Expr {
            line,
            kind: ExprKind::Slice(parts),
        })
    }

    fn comprehensions(&mut self) -> Parsed<Vec<Comprehension>> {
        let mut all = Vec::new();
        while self.is(&TokenKind::For) {
            self.bump();
            let target = self.loop_target()?;
            self.expect(&TokenKind::In)?;
            let iter = self.bool_expr(BoolOp::Or)?;
            let mut ifs = Vec::new();
            while self.eat(&TokenKind::If) {
                ifs.push(match self.is(&TokenKind::Lambda) {
                    true => self.expr()?,
                    false => self.condition()?,
                });
            }
            all.push(Comprehension { target, iter, ifs });
            if all.len() > 16 {
                return Err(self.err("too many `for` in one comprehension"));
            }
        }
        if self.is(&TokenKind::Async) {
            return Err(self.unexpected());
        }
        Ok(all)
    }

    /// A condition in a comprehension, where an `if` starts the next one.
    fn condition(&mut self) -> Parsed<Expr> {
        if matches!(self.kind(), TokenKind::Ident(_))
            && matches!(self.kind_at(1), TokenKind::ColonEq)
        {
            return self.named_expr();
        }
        self.bool_expr(BoolOp::Or)
    }

    fn atom(&mut self) -> Parsed<Expr> {
        let line = self.line();
        let kind = match self.kind() {
            TokenKind::Str(_) | TokenKind::FStr(_) | TokenKind::Bytes(_) => return self.texts(),
            TokenKind::LParen => return self.deeper(Self::brackets),
            TokenKind::LBracket => {
                return self.deeper(|this| {
                    this.bump();
                    let (items, generators) = this.items(&TokenKind::RBracket)?;
                    Ok(Expr {
                        line,
                        kind: Self::list_or_comp(items, generators),
                    })
                });
            }
            TokenKind::LBrace => return self.deeper(Self::braces),
            TokenKind::Ident(name) => ExprKind::Name(name.clone()),
            TokenKind::Int(n) => ExprKind::Int(*n),
            TokenKind::Big(n) => ExprKind::Big(n.clone()),
            TokenKind::Float(x) => ExprKind::Float(*x),
            TokenKind::True => ExprKind::Bool(true),
            TokenKind::False => ExprKind::Bool(false),
            TokenKind::None => ExprKind::None,
            TokenKind::Ellipsis => ExprKind::Ellipsis,
            TokenKind::Lambda | TokenKind::Not => {
                // `1 + lambda: 2` and `1 + not x` need brackets.
                return Err(self.unexpected());
            }
            _ => return Err(self.unexpected()),
        };
        self.bump();
        Ok(Expr { line, kind })
    }

    fn list_or_comp(mut items: Vec<Expr>, generators: Vec<Comprehension>) -> ExprKind {
        if generators.is_empty() {
            return ExprKind::List(items);
        }
        ExprKind::ListComp {
            elt: Box::new(items.remove(0)),
            generators,
        }
    }

    /// The values up to and with the closing bracket, or one value and its `for`.
    fn items(&mut self, end: &TokenKind) -> Parsed<(Vec<Expr>, Vec<Comprehension>)> {
        let mut items = Vec::new();
        while !self.is(end) {
            let one = match self.is(&TokenKind::Star) {
                true => self.star_expr()?,
                false => self.named_expr()?,
            };
            let starred = matches!(one.kind, ExprKind::Starred(_));
            items.push(one);
            if self.is(&TokenKind::For) && items.len() == 1 {
                if starred {
                    return Err(self.err("iterable unpacking cannot be used in comprehension"));
                }
                let generators = self.comprehensions()?;
                self.close(end)?;
                return Ok((items, generators));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.close(end)?;
        Ok((items, Vec::new()))
    }

    fn brackets(&mut self) -> Parsed<Expr> {
        let line = self.line();
        self.bump();
        if self.is(&TokenKind::Yield) {
            let value = self.yield_expr()?;
            self.close(&TokenKind::RParen)?;
            return Ok(value);
        }
        let mut items = Vec::new();
        let mut row = false;
        while !self.is(&TokenKind::RParen) {
            items.push(match self.is(&TokenKind::Star) {
                true => self.star_expr()?,
                false => self.named_expr()?,
            });
            if self.is(&TokenKind::For) && items.len() == 1 && !row {
                let generators = self.comprehensions()?;
                self.close(&TokenKind::RParen)?;
                return Ok(Expr {
                    line,
                    kind: ExprKind::Generator {
                        elt: Box::new(items.remove(0)),
                        generators,
                    },
                });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            row = true;
        }
        self.close(&TokenKind::RParen)?;
        if items.len() == 1 && !row {
            let one = items.remove(0);
            if matches!(one.kind, ExprKind::Starred(_)) {
                return Err(self.err_on(line, "cannot use starred expression here"));
            }
            return Ok(one);
        }
        Ok(Expr {
            line,
            kind: ExprKind::Tuple(items),
        })
    }

    fn braces(&mut self) -> Parsed<Expr> {
        let line = self.line();
        self.bump();
        let mut entries: Vec<(Option<Expr>, Expr)> = Vec::new();
        if self.eat(&TokenKind::RBrace) {
            return Ok(Expr {
                line,
                kind: ExprKind::Dict(entries),
            });
        }
        loop {
            if self.is(&TokenKind::RBrace) {
                break;
            }
            if self.eat(&TokenKind::DoubleStar) {
                entries.push((None, self.binary(1)?));
            } else {
                let key = match self.is(&TokenKind::Star) {
                    true => self.star_expr()?,
                    false => self.named_expr()?,
                };
                if entries.is_empty() && !self.is(&TokenKind::Colon) {
                    if self.is(&TokenKind::For) {
                        let generators = self.comprehensions()?;
                        self.close(&TokenKind::RBrace)?;
                        let elt = Box::new(key);
                        return Ok(Expr {
                            line,
                            kind: ExprKind::SetComp { elt, generators },
                        });
                    }
                    let mut items = vec![key];
                    if self.eat(&TokenKind::Comma) {
                        items.extend(self.items(&TokenKind::RBrace)?.0);
                    } else {
                        self.close(&TokenKind::RBrace)?;
                    }
                    return Ok(Expr {
                        line,
                        kind: ExprKind::Set(items),
                    });
                }
                if !self.eat(&TokenKind::Colon) {
                    return Err(self.err("':' expected after dictionary key"));
                }
                if matches!(self.kind(), TokenKind::Comma | TokenKind::RBrace) {
                    return Err(self.err("expression expected after dictionary key and ':'"));
                }
                let value = self.expr()?;
                if self.is(&TokenKind::For) && entries.is_empty() {
                    let generators = self.comprehensions()?;
                    self.close(&TokenKind::RBrace)?;
                    return Ok(Expr {
                        line,
                        kind: ExprKind::DictComp {
                            key: Box::new(key),
                            value: Box::new(value),
                            generators,
                        },
                    });
                }
                entries.push((Some(key), value));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.close(&TokenKind::RBrace)?;
        Ok(Expr {
            line,
            kind: ExprKind::Dict(entries),
        })
    }

    /// Texts one after the other are one text.
    fn texts(&mut self) -> Parsed<Expr> {
        let line = self.line();
        let mut parts: Vec<FStringPart> = Vec::new();
        let mut text = String::new();
        let mut bytes: Option<Vec<u8>> = None;
        let (mut formatted, mut plain) = (false, false);
        loop {
            match self.kind().clone() {
                TokenKind::Str(more) => {
                    plain = true;
                    text.push_str(&more);
                }
                TokenKind::Bytes(more) => bytes.get_or_insert_default().extend(more),
                TokenKind::FStr(more) => {
                    (plain, formatted) = (true, true);
                    if !text.is_empty() {
                        parts.push(FStringPart::Literal(std::mem::take(&mut text)));
                    }
                    parts.extend(self.f_parts(more)?);
                }
                _ => break,
            }
            if plain && bytes.is_some() {
                return Err(self.err("cannot mix bytes and nonbytes literals"));
            }
            self.bump();
        }
        let kind = match bytes {
            Some(bytes) => ExprKind::Bytes(bytes),
            None if !formatted => ExprKind::Str(text),
            None => {
                if !text.is_empty() {
                    parts.push(FStringPart::Literal(text));
                }
                ExprKind::FString(parts)
            }
        };
        Ok(Expr { line, kind })
    }

    fn f_parts(&mut self, parts: Vec<FPart>) -> Parsed<Vec<FStringPart>> {
        let mut out = Vec::new();
        for part in parts {
            match part {
                FPart::Text(text) => out.push(FStringPart::Literal(text)),
                FPart::Value {
                    source,
                    line,
                    col,
                    shown,
                    mut conversion,
                    spec,
                } => {
                    if self.depth + 2 >= MAX_NESTING_DEPTH {
                        return Err(self.err("f-string: expressions nested too deeply"));
                    }
                    // Between brackets the value may go over several lines.
                    let source = format!("({source}\n)");
                    let tokens = tokenize_at(self.file, &source, line, col.saturating_sub(1))?;
                    let mut inner = Parser::new(self.file, tokens, self.depth + 1);
                    inner.yields = std::mem::take(&mut self.yields);
                    let expr = inner.atom()?;
                    self.yields = std::mem::take(&mut inner.yields);
                    if let Some(shown) = shown {
                        out.push(FStringPart::Literal(shown));
                        if conversion.is_none() && spec.is_none() {
                            conversion = Some('r');
                        }
                    }
                    let format_spec = match spec {
                        Some(spec) => Some(self.f_parts(spec)?),
                        None => None,
                    };
                    out.push(FStringPart::Formatted {
                        expr,
                        format_spec,
                        conversion,
                    });
                }
            }
        }
        Ok(out)
    }
}
