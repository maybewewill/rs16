//! Indentation-aware Python 3 lexer (pure Rust, zero `unsafe`).

use crate::bigint::BigInt;
use crate::error::PyError;

/// Maximum nesting depth for parentheses/brackets/braces, f-string braces, indentation, and AST recursion.
pub const MAX_NESTING_DEPTH: usize = 64;
/// The most f-strings inside each other.
const MOST_TEXTS: usize = 8;

/// A part of an f-string.
#[derive(Debug, Clone, PartialEq)]
pub enum FPart {
    Text(String),
    Value {
        /// The expression as it was written, and where it starts.
        source: String,
        line: usize,
        col: usize,
        /// `{x=}`: what is shown in front of the value.
        shown: Option<String>,
        conversion: Option<char>,
        spec: Option<Vec<FPart>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Structure
    Indent,
    Dedent,
    Newline,
    Eof,

    // Literals & Names
    Int(i64),
    Big(BigInt),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    FStr(Vec<FPart>),
    Ident(String),

    // Keywords
    False,
    None,
    True,
    And,
    As,
    Assert,
    Async,
    Await,
    Break,
    Class,
    Continue,
    Def,
    Del,
    Elif,
    Else,
    Except,
    Finally,
    For,
    From,
    Global,
    If,
    Import,
    In,
    Is,
    Lambda,
    Nonlocal,
    Not,
    Or,
    Pass,
    Raise,
    Return,
    Try,
    While,
    With,
    Yield,

    // Operators & Delimiters
    Plus,
    Minus,
    Star,
    DoubleStar,
    Slash,
    DoubleSlash,
    Percent,
    At,
    Eq,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    PlusEq,
    MinusEq,
    StarEq,
    DoubleStarEq,
    SlashEq,
    DoubleSlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    LShiftEq,
    RShiftEq,
    AtEq,
    ColonEq,
    Amp,
    Pipe,
    Caret,
    Tilde,
    LShift,
    RShift,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    Semi,
    Arrow,
    Ellipsis,
}

const KEYWORDS: &[(&str, TokenKind)] = &[
    ("False", TokenKind::False),
    ("None", TokenKind::None),
    ("True", TokenKind::True),
    ("and", TokenKind::And),
    ("as", TokenKind::As),
    ("assert", TokenKind::Assert),
    ("async", TokenKind::Async),
    ("await", TokenKind::Await),
    ("break", TokenKind::Break),
    ("class", TokenKind::Class),
    ("continue", TokenKind::Continue),
    ("def", TokenKind::Def),
    ("del", TokenKind::Del),
    ("elif", TokenKind::Elif),
    ("else", TokenKind::Else),
    ("except", TokenKind::Except),
    ("finally", TokenKind::Finally),
    ("for", TokenKind::For),
    ("from", TokenKind::From),
    ("global", TokenKind::Global),
    ("if", TokenKind::If),
    ("import", TokenKind::Import),
    ("in", TokenKind::In),
    ("is", TokenKind::Is),
    ("lambda", TokenKind::Lambda),
    ("nonlocal", TokenKind::Nonlocal),
    ("not", TokenKind::Not),
    ("or", TokenKind::Or),
    ("pass", TokenKind::Pass),
    ("raise", TokenKind::Raise),
    ("return", TokenKind::Return),
    ("try", TokenKind::Try),
    ("while", TokenKind::While),
    ("with", TokenKind::With),
    ("yield", TokenKind::Yield),
];

/// The longest first: `**=` before `**` before `*`.
const SIGNS: &[(&str, TokenKind)] = &[
    ("**=", TokenKind::DoubleStarEq),
    ("//=", TokenKind::DoubleSlashEq),
    ("<<=", TokenKind::LShiftEq),
    (">>=", TokenKind::RShiftEq),
    ("...", TokenKind::Ellipsis),
    ("**", TokenKind::DoubleStar),
    ("//", TokenKind::DoubleSlash),
    ("==", TokenKind::EqEq),
    ("!=", TokenKind::NotEq),
    ("<=", TokenKind::LtEq),
    (">=", TokenKind::GtEq),
    ("+=", TokenKind::PlusEq),
    ("-=", TokenKind::MinusEq),
    ("*=", TokenKind::StarEq),
    ("/=", TokenKind::SlashEq),
    ("%=", TokenKind::PercentEq),
    ("&=", TokenKind::AmpEq),
    ("|=", TokenKind::PipeEq),
    ("^=", TokenKind::CaretEq),
    ("@=", TokenKind::AtEq),
    ("<<", TokenKind::LShift),
    (">>", TokenKind::RShift),
    (":=", TokenKind::ColonEq),
    ("->", TokenKind::Arrow),
    ("+", TokenKind::Plus),
    ("-", TokenKind::Minus),
    ("*", TokenKind::Star),
    ("/", TokenKind::Slash),
    ("%", TokenKind::Percent),
    ("@", TokenKind::At),
    ("=", TokenKind::Eq),
    ("<", TokenKind::Lt),
    (">", TokenKind::Gt),
    ("&", TokenKind::Amp),
    ("|", TokenKind::Pipe),
    ("^", TokenKind::Caret),
    ("~", TokenKind::Tilde),
    ("(", TokenKind::LParen),
    (")", TokenKind::RParen),
    ("[", TokenKind::LBracket),
    ("]", TokenKind::RBracket),
    ("{", TokenKind::LBrace),
    ("}", TokenKind::RBrace),
    (",", TokenKind::Comma),
    (":", TokenKind::Colon),
    (".", TokenKind::Dot),
    (";", TokenKind::Semi),
];

impl TokenKind {
    /// The token as it is written, for errors.
    pub fn shown(&self) -> String {
        let mut words = KEYWORDS.iter().chain(SIGNS);
        if let Some((word, _)) = words.find(|(_, kind)| kind == self) {
            return format!("'{word}'");
        }
        match self {
            Self::Ident(name) => format!("'{name}'"),
            Self::Int(n) => format!("'{n}'"),
            Self::Big(n) => format!("'{n}'"),
            Self::Float(x) => format!("'{x}'"),
            Self::Str(_) | Self::Bytes(_) | Self::FStr(_) => "a text".to_string(),
            Self::Indent => "an indented line".to_string(),
            Self::Dedent => "the end of the block".to_string(),
            Self::Newline => "the end of the line".to_string(),
            _ => "the end of the file".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

pub fn tokenize(file: &str, src: &str) -> Result<Vec<Token>, PyError> {
    tokenize_at(file, src, 1, 1)
}

/// `line` and `col` are where `src` starts in the file.
pub fn tokenize_at(file: &str, src: &str, line: usize, col: usize) -> Result<Vec<Token>, PyError> {
    let clean = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    // Every end of a line is one letter from here on.
    let clean = clean.replace("\r\n", "\n").replace('\r', "\n");
    let mut lexer = Lexer {
        file,
        chars: clean.chars().collect(),
        pos: 0,
        line,
        col,
        open: Vec::new(),
        indents: vec![(0, 0)],
        at_line_start: true,
        texts: 0,
        tokens: Vec::new(),
    };
    lexer.run()?;
    Ok(lexer.tokens)
}

struct Lexer<'a> {
    file: &'a str,
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
    /// The brackets that are open, with their places.
    open: Vec<(char, usize, usize)>,
    /// How far the blocks are indented, with a tab as 8 letters and as 1.
    indents: Vec<(usize, usize)>,
    at_line_start: bool,
    /// How many f-strings it is in.
    texts: usize,
    tokens: Vec<Token>,
}

impl Lexer<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn eat(&mut self, ch: char) -> bool {
        let there = self.peek() == Some(ch);
        if there {
            self.bump();
        }
        there
    }

    fn err(&self, msg: impl Into<String>) -> PyError {
        PyError::syntax(self.file, self.line, self.col, msg)
    }

    fn err_at(&self, (line, col): (usize, usize), msg: impl Into<String>) -> PyError {
        PyError::syntax(self.file, line, col, msg)
    }

    fn push(&mut self, kind: TokenKind, (line, col): (usize, usize)) {
        self.tokens.push(Token { kind, line, col });
    }

    fn run(&mut self) -> Result<(), PyError> {
        while self.pos < self.chars.len() {
            if self.at_line_start && self.open.is_empty() {
                self.indentation()?;
            }
            let Some(ch) = self.peek() else {
                break;
            };
            let place = (self.line, self.col);
            match ch {
                ' ' | '\t' | '\x0C' => {
                    self.bump();
                }
                '\n' => {
                    self.bump();
                    self.newline(place);
                }
                '\\' => {
                    self.bump();
                    if !self.eat('\n') {
                        let why = "unexpected character after line continuation character";
                        return Err(self.err(why));
                    }
                }
                '#' => self.comment(),
                _ => {
                    let kind = self.token(ch)?;
                    self.push(kind, place);
                    self.at_line_start = false;
                }
            }
        }
        if let Some((bracket, line, col)) = self.open.last() {
            return Err(self.err_at((*line, *col), format!("'{bracket}' was never closed")));
        }
        let place = (self.line, self.col);
        let whole = matches!(
            self.tokens.last().map(|t| &t.kind),
            None | Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent)
        );
        if !whole {
            self.push(TokenKind::Newline, place);
        }
        for _ in 1..self.indents.len() {
            self.push(TokenKind::Dedent, place);
        }
        self.push(TokenKind::Eof, place);
        Ok(())
    }

    fn comment(&mut self) {
        while !matches!(self.peek(), None | Some('\n')) {
            self.bump();
        }
    }

    fn newline(&mut self, place: (usize, usize)) {
        if !self.open.is_empty() {
            return;
        }
        let last = self.tokens.last().map(|t| &t.kind);
        if !matches!(
            last,
            None | Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent)
        ) {
            self.push(TokenKind::Newline, place);
        }
        self.at_line_start = true;
    }

    /// Looks for the first line with something in it, and how far that is indented.
    fn indentation(&mut self) -> Result<(), PyError> {
        let indent = loop {
            let mut indent = (0, 0);
            loop {
                indent = match self.peek() {
                    Some(' ') => (indent.0 + 1, indent.1 + 1),
                    Some('\t') => ((indent.0 / 8 + 1) * 8, indent.1 + 1),
                    Some('\x0C') => (0, 0),
                    _ => break,
                };
                self.bump();
            }
            match self.peek() {
                None => return Ok(()),
                Some('\n') => {
                    self.bump();
                }
                Some('#') => self.comment(),
                Some(_) => break indent,
            }
        };
        self.at_line_start = false;
        let place = (self.line, self.col);
        let top = *self.indents.last().unwrap_or(&(0, 0));
        let mixed =
            (indent.0 > top.0) != (indent.1 > top.1) || (indent.0 == top.0) != (indent.1 == top.1);
        if mixed {
            return Err(self.err("inconsistent use of tabs and spaces in indentation"));
        }
        if indent.0 > top.0 {
            if self.indents.len() > MAX_NESTING_DEPTH {
                return Err(self.err("too many levels of indentation"));
            }
            self.indents.push(indent);
            self.push(TokenKind::Indent, place);
            return Ok(());
        }
        while self.indents.last().is_some_and(|top| top.0 > indent.0) {
            self.indents.pop();
            self.push(TokenKind::Dedent, place);
        }
        if self.indents.last().map(|top| top.0) != Some(indent.0) {
            return Err(self.err("unindent does not match any outer indentation level"));
        }
        Ok(())
    }

    fn token(&mut self, ch: char) -> Result<TokenKind, PyError> {
        if ch.is_ascii_digit() || (ch == '.' && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()))
        {
            return self.number();
        }
        if matches!(ch, '\'' | '"') {
            return self.string("");
        }
        if is_ident_start(ch) {
            return self.word();
        }
        self.sign(ch)
    }

    fn word(&mut self) -> Result<TokenKind, PyError> {
        let start = self.pos;
        while self.peek().is_some_and(is_ident_continue) {
            self.bump();
        }
        let word: String = self.chars[start..self.pos].iter().collect();
        if word.len() <= 2 && matches!(self.peek(), Some('\'' | '"')) {
            let prefix = word.to_ascii_lowercase();
            if matches!(
                prefix.as_str(),
                "f" | "r" | "u" | "b" | "fr" | "rf" | "br" | "rb"
            ) {
                return self.string(&prefix);
            }
        }
        let known = KEYWORDS.iter().find(|(name, _)| *name == word);
        Ok(known.map_or(TokenKind::Ident(word), |(_, kind)| kind.clone()))
    }

    fn sign(&mut self, ch: char) -> Result<TokenKind, PyError> {
        let place = (self.line, self.col);
        let is_here = |sign: &str| {
            let mut letters = sign.chars().enumerate();
            letters.all(|(i, c)| self.peek_at(i) == Some(c))
        };
        let Some((sign, kind)) = SIGNS.iter().find(|(sign, _)| is_here(sign)) else {
            return Err(match ch {
                '$' | '?' | '!' | '`' => self.err("invalid syntax"),
                _ => self.err(format!(
                    "invalid character '{ch}' (U+{:04X})",
                    u32::from(ch)
                )),
            });
        };
        match ch {
            '(' | '[' | '{' => {
                if self.open.len() >= MAX_NESTING_DEPTH {
                    return Err(self.err("too many nested parentheses"));
                }
                self.open.push((ch, place.0, place.1));
            }
            ')' | ']' | '}' => {
                let wanted = match ch {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                match self.open.pop() {
                    None => return Err(self.err(format!("unmatched '{ch}'"))),
                    Some((open, line, _)) if open != wanted => {
                        let on = match line == place.0 {
                            true => String::new(),
                            false => format!(" on line {line}"),
                        };
                        let why = format!(
                            "closing parenthesis '{ch}' does not match opening parenthesis '{open}'{on}"
                        );
                        return Err(self.err(why));
                    }
                    Some(_) => {}
                }
            }
            _ => {}
        }
        for _ in 0..sign.len() {
            self.bump();
        }
        Ok(kind.clone())
    }

    fn digits(&mut self, radix: u32, out: &mut String) -> Result<(), PyError> {
        while let Some(c) = self.peek() {
            if c == '_' {
                let between = self.pos > 0
                    && self.chars[self.pos - 1].is_ascii_alphanumeric()
                    && self.peek_at(1).is_some_and(|c| c.is_digit(radix));
                if !between {
                    return Err(self.err("invalid decimal literal"));
                }
            } else if c.is_digit(radix) {
                out.push(c);
            } else {
                break;
            }
            self.bump();
        }
        Ok(())
    }

    fn number(&mut self) -> Result<TokenKind, PyError> {
        let place = (self.line, self.col);
        let radix = match (self.peek(), self.peek_at(1)) {
            (Some('0'), Some('x' | 'X')) => 16,
            (Some('0'), Some('b' | 'B')) => 2,
            (Some('0'), Some('o' | 'O')) => 8,
            _ => 10,
        };
        let name = match radix {
            16 => "hexadecimal",
            8 => "octal",
            2 => "binary",
            _ => "decimal",
        };
        let mut text = String::new();
        let mut float = false;
        if radix != 10 {
            self.bump();
            self.bump();
            self.eat('_');
        }
        self.digits(radix, &mut text)?;
        if radix == 10 {
            if self.peek() == Some('.') {
                float = true;
                text.push('.');
                self.bump();
                self.digits(10, &mut text)?;
            }
            let after = self.peek_at(1);
            let power = after.is_some_and(|c| c.is_ascii_digit())
                || matches!(after, Some('+' | '-'))
                    && self.peek_at(2).is_some_and(|c| c.is_ascii_digit());
            if matches!(self.peek(), Some('e' | 'E')) && power {
                float = true;
                text.push('e');
                self.bump();
                if let Some(sign @ ('+' | '-')) = self.peek() {
                    text.push(sign);
                    self.bump();
                }
                self.digits(10, &mut text)?;
            }
            if matches!(self.peek(), Some('j' | 'J')) {
                return Err(self.err("complex numbers are not supported here"));
            }
        }
        if let Some(next) = self.peek().filter(|c| is_ident_continue(*c)) {
            // `1if x else 2` is allowed, as in Python.
            let rest: String = self.chars[self.pos..]
                .iter()
                .take_while(|c| c.is_alphabetic())
                .collect();
            let word =
                ["and", "else", "for", "if", "in", "is", "not", "or"].contains(&rest.as_str());
            if !word || radix != 10 {
                return Err(match next.is_ascii_digit() {
                    true => self.err(format!("invalid digit '{next}' in {name} literal")),
                    false => self.err_at(place, format!("invalid {name} literal")),
                });
            }
        }
        if float {
            let value = text.parse::<f64>();
            return match value {
                Ok(value) => Ok(TokenKind::Float(value)),
                Err(_) => Err(self.err_at(place, "invalid decimal literal")),
            };
        }
        if radix == 10 && text.len() > 1 && text.starts_with('0') && text.bytes().any(|b| b != b'0')
        {
            let why = "leading zeros in decimal integer literals are not permitted; use an 0o prefix \
                       for octal integers";
            return Err(self.err_at(place, why));
        }
        if let Ok(value) = i64::from_str_radix(&text, radix) {
            return Ok(TokenKind::Int(value));
        }
        match BigInt::parse(&text, radix) {
            Some(value) => Ok(TokenKind::Big(value)),
            None if text.is_empty() => Err(self.err_at(place, format!("invalid {name} literal"))),
            None => Err(self.err_at(place, "this number is too large")),
        }
    }

    /// A text from its first quote on; `prefix` in small letters.
    fn string(&mut self, prefix: &str) -> Result<TokenKind, PyError> {
        let place = (self.line, self.col);
        let quote = self.bump().unwrap_or('"');
        let triple = self.peek() == Some(quote) && self.peek_at(1) == Some(quote);
        if triple {
            self.bump();
            self.bump();
        }
        let raw = prefix.contains('r');
        if prefix.contains('f') {
            self.texts += 1;
            if self.texts > MOST_TEXTS {
                return Err(self.err("f-string: expressions nested too deeply"));
            }
            let parts = self.f_parts(quote, triple, raw, 0, place)?;
            self.texts -= 1;
            return Ok(TokenKind::FStr(parts));
        }
        let mut text = String::new();
        while !self.at_end(quote, triple, place, "")? {
            let ch = self.bump().unwrap_or_default();
            text.push(ch);
            if ch == '\\'
                && let Some(next) = self.bump()
            {
                text.push(next);
            }
        }
        if prefix.contains('b') {
            if let Some(c) = text.chars().find(|c| !c.is_ascii()) {
                let why = format!("bytes can only contain ASCII literal characters, not '{c}'");
                return Err(self.err_at(place, why));
            }
            let bytes = match raw {
                true => text.into_bytes(),
                false => unescape_bytes(&text).map_err(|why| self.err_at(place, why))?,
            };
            return Ok(TokenKind::Bytes(bytes));
        }
        Ok(TokenKind::Str(match raw {
            true => text,
            false => unescape(&text).map_err(|why| self.err_at(place, why))?,
        }))
    }

    /// Whether the closing quotes are next, which it takes. The end of the line or of the file is
    /// an error.
    fn at_end(
        &mut self,
        quote: char,
        triple: bool,
        place: (usize, usize),
        kind: &str,
    ) -> Result<bool, PyError> {
        match self.peek() {
            Some(c) if c == quote => {
                if !triple {
                    self.bump();
                    return Ok(true);
                }
                let all = self.peek_at(1) == Some(quote) && self.peek_at(2) == Some(quote);
                if all {
                    for _ in 0..3 {
                        self.bump();
                    }
                }
                Ok(all)
            }
            None | Some('\n') if !triple => {
                Err(self.err_at(place, format!("unterminated {kind}string literal")))
            }
            None => {
                let why = format!("unterminated triple-quoted {kind}string literal");
                Err(self.err_at(place, why))
            }
            _ => Ok(false),
        }
    }

    /// The parts of an f-string up to its end; with `depth` those of a format up to its `}`, which
    /// stays.
    fn f_parts(
        &mut self,
        quote: char,
        triple: bool,
        raw: bool,
        depth: usize,
        place: (usize, usize),
    ) -> Result<Vec<FPart>, PyError> {
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            if depth > 0 && self.peek() == Some('}') {
                break;
            }
            if depth > 0 && self.peek() == Some(quote) && !triple {
                return Err(self.err("f-string: expecting '}'"));
            }
            if self.at_end(quote, triple, place, "f-")? {
                if depth > 0 {
                    return Err(self.err("f-string: expecting '}'"));
                }
                break;
            }
            let at = (self.line, self.col);
            let ch = self.bump().unwrap_or_default();
            match ch {
                '{' if self.peek() == Some('{') && depth == 0 => {
                    self.bump();
                    text.push('{');
                }
                '}' if self.peek() == Some('}') => {
                    self.bump();
                    text.push('}');
                }
                '}' => return Err(self.err_at(at, "f-string: single '}' is not allowed")),
                '{' => {
                    if depth >= 2 {
                        return Err(self.err_at(at, "f-string: expressions nested too deeply"));
                    }
                    self.f_text(&mut text, raw, &mut parts, at)?;
                    let value = self.f_value(quote, triple, raw, depth, place)?;
                    // `{x=}` is a text and a value.
                    parts.push(value);
                }
                '\\' => {
                    text.push('\\');
                    match self.peek() {
                        // `\{` is a backslash and a value.
                        Some('{') if self.peek_at(1) != Some('{') => {}
                        Some('N') if !raw && self.peek_at(1) == Some('{') => {
                            return Err(self.err(NAMED));
                        }
                        Some(c) => {
                            self.bump();
                            text.push(c);
                            if (c == '{' || c == '}') && self.peek() == Some(c) {
                                self.bump();
                            }
                        }
                        None => {}
                    }
                }
                ch => text.push(ch),
            }
        }
        let at = (self.line, self.col);
        self.f_text(&mut text, raw, &mut parts, at)?;
        Ok(parts)
    }

    fn f_text(
        &self,
        text: &mut String,
        raw: bool,
        parts: &mut Vec<FPart>,
        at: (usize, usize),
    ) -> Result<(), PyError> {
        if text.is_empty() {
            return Ok(());
        }
        let text = std::mem::take(text);
        parts.push(FPart::Text(match raw {
            true => text,
            false => unescape(&text).map_err(|why| self.err_at(at, why))?,
        }));
        Ok(())
    }

    /// `x + 1!r:>5}` after its `{`.
    fn f_value(
        &mut self,
        quote: char,
        triple: bool,
        raw: bool,
        depth: usize,
        place: (usize, usize),
    ) -> Result<FPart, PyError> {
        let (line, col, start) = (self.line, self.col, self.pos);
        // The brackets of the expression are counted beside those around the text.
        let outer = std::mem::take(&mut self.open);
        let mut shown = None;
        let end = loop {
            let Some(ch) = self.peek() else {
                return Err(self.err_at(place, "f-string: expecting '}'"));
            };
            let inside = !self.open.is_empty();
            match ch {
                '}' if !inside => break self.pos,
                ':' if !inside => break self.pos,
                '!' if !inside && self.peek_at(1) != Some('=') => break self.pos,
                '=' if !inside
                    && self.peek_at(1) != Some('=')
                    && !matches!(
                        self.chars.get(self.pos.wrapping_sub(1)),
                        Some('=' | '!' | '<' | '>' | ':')
                    ) =>
                {
                    let end = self.pos;
                    self.bump();
                    while self.peek().is_some_and(char::is_whitespace) {
                        self.bump();
                    }
                    if !matches!(self.peek(), Some('}' | ':' | '!')) {
                        return Err(self.err("f-string: expecting '!', or ':', or '}'"));
                    }
                    shown = Some(self.chars[start..self.pos].iter().collect());
                    break end;
                }
                '#' => {
                    if !triple {
                        return Err(self.err("f-string expression part cannot include '#'"));
                    }
                    self.comment();
                }
                '\'' | '"' => {
                    self.token(ch)?;
                }
                '\n' | ' ' | '\t' => {
                    self.bump();
                }
                '\\' => {
                    let why = "f-string expression part cannot include a backslash";
                    return Err(self.err(why));
                }
                '$' | '?' => return Err(self.err("f-string: invalid syntax")),
                '!' | '=' => {
                    self.bump();
                    self.eat('=');
                }
                c if is_ident_start(c) => {
                    // A text with a prefix is one token.
                    self.word()?;
                }
                c if c.is_ascii_digit() => {
                    self.number()?;
                }
                _ => {
                    if let Err(error) = self.sign(ch) {
                        return Err(match error {
                            PyError::Syntax { message, .. } => {
                                self.err(format!("f-string: {message}"))
                            }
                            other => other,
                        });
                    }
                }
            }
        };
        self.open = outer;
        let source: String = self.chars[start..end].iter().collect();
        if source.trim().is_empty() {
            let why = match self.peek() {
                Some('!') => "f-string: valid expression required before '!'",
                Some(':') => "f-string: valid expression required before ':'",
                _ => "f-string: valid expression required before '}'",
            };
            return Err(self.err_at((line, col), why));
        }
        let mut conversion = None;
        if self.eat('!') {
            match self.peek() {
                Some(letter @ ('r' | 's' | 'a'))
                    if !self.peek_at(1).is_some_and(is_ident_continue) =>
                {
                    conversion = Some(letter);
                    self.bump();
                }
                Some(c) if is_ident_start(c) => {
                    let start = self.pos;
                    while self.peek().is_some_and(is_ident_continue) {
                        self.bump();
                    }
                    let name: String = self.chars[start..self.pos].iter().collect();
                    let why = format!(
                        "f-string: invalid conversion character '{name}': expected 's', 'r', or 'a'"
                    );
                    return Err(self.err(why));
                }
                _ => return Err(self.err("f-string: missing conversion character")),
            }
        }
        let spec = match self.eat(':') {
            true => Some(self.f_parts(quote, triple, raw, depth + 1, place)?),
            false => None,
        };
        if !self.eat('}') {
            return Err(self.err("f-string: expecting '}'"));
        }
        Ok(FPart::Value {
            source,
            line,
            col,
            shown,
            conversion,
            spec,
        })
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

const NAMED: &str = "\\N{...} is not supported here: write the character itself or \\uXXXX";

/// What an escape after a backslash stands for; `None` leaves it as it is written.
fn escape(
    letters: &mut std::iter::Peekable<std::str::Chars<'_>>,
    bytes: bool,
) -> Result<Option<u32>, String> {
    let Some(c) = letters.peek().copied() else {
        return Ok(None);
    };
    let code = match c {
        '\\' | '\'' | '"' => u32::from(c),
        'a' => 7,
        'b' => 8,
        't' => 9,
        'n' => 10,
        'v' => 11,
        'f' => 12,
        'r' => 13,
        '0'..='7' => {
            let mut code = 0;
            for _ in 0..3 {
                let Some(digit) = letters.peek().and_then(|c| c.to_digit(8)) else {
                    break;
                };
                code = code * 8 + digit;
                letters.next();
            }
            return Ok(Some(code));
        }
        'x' | 'u' | 'U' if c == 'x' || !bytes => {
            letters.next();
            let len = match c {
                'x' => 2,
                'u' => 4,
                _ => 8,
            };
            let mut code = 0u32;
            for _ in 0..len {
                let Some(digit) = letters.peek().and_then(|c| c.to_digit(16)) else {
                    let shape = format!("\\{c}{}", "X".repeat(len));
                    return Err(match bytes {
                        true => "(value error) invalid \\x escape at this place".to_string(),
                        false => format!(
                            "(unicode error) 'unicodeescape' codec can't decode bytes: truncated \
                             {shape} escape"
                        ),
                    });
                };
                code = code.wrapping_mul(16) + digit;
                letters.next();
            }
            return Ok(Some(code));
        }
        'N' if !bytes => return Err(NAMED.to_string()),
        _ => return Ok(None),
    };
    letters.next();
    Ok(Some(code))
}

pub fn unescape(raw: &str) -> Result<String, String> {
    if !raw.contains('\\') {
        return Ok(raw.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut letters = raw.chars().peekable();
    while let Some(c) = letters.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        if letters.peek() == Some(&'\n') {
            letters.next();
            continue;
        }
        match escape(&mut letters, false)? {
            Some(code) => out.push(char::from_u32(code).ok_or_else(|| {
                format!("\\u{code:04x} is half of a character and cannot stand alone here")
            })?),
            None => out.push('\\'),
        }
    }
    Ok(out)
}

fn unescape_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut letters = raw.chars().peekable();
    while let Some(c) = letters.next() {
        if c != '\\' {
            out.push(c as u8);
            continue;
        }
        if letters.peek() == Some(&'\n') {
            letters.next();
            continue;
        }
        out.push(escape(&mut letters, true)?.map_or(b'\\', |code| code as u8));
    }
    Ok(out)
}
