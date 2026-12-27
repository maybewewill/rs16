//! Reads the functions of the Rust, C++ and Go kits: how each is written, and which functions of
//! the server it calls. By these calls a function of one language finds the same one in another.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kit {
    Rust,
    Cpp,
    Go,
}

impl Kit {
    pub const ALL: [Self; 3] = [Self::Rust, Self::Cpp, Self::Go];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Cpp => "cpp",
            Self::Go => "go",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Cpp => "C++",
            Self::Go => "Go",
        }
    }
}

/// A function or method that a plugin can call.
#[derive(Debug, Clone)]
pub struct SdkFn {
    /// The type it belongs to, or nothing.
    pub owner: String,
    /// The module (Rust) or the namespace (C++) of a free function.
    pub path: String,
    pub name: String,
    pub signature: String,
    pub calls: BTreeSet<String>,
    public: bool,
    /// Functions named in its body.
    uses: BTreeSet<String>,
    file: usize,
}

impl SdkFn {
    /// The signature, with a line above that says whose function it is where it does not say so
    /// itself.
    pub fn shown(&self, kit: Kit) -> String {
        let above = match (kit, self.owner.as_str(), self.path.as_str()) {
            (Kit::Go, ..) | (_, "", "") => return self.signature.clone(),
            (Kit::Rust, "HostBridge", _) => "// a method of `host`".to_string(),
            (Kit::Rust, "", module) => format!("// module {module}"),
            (Kit::Cpp, "", space) => format!("// namespace cs16::{space}"),
            (_, owner, _) => format!("// {owner}"),
        };
        format!("{above}\n{}", self.signature)
    }
}

/// All public functions of one kit.
pub fn read(root: &Path, kit: Kit) -> Result<Vec<SdkFn>, String> {
    let (folders, ending): (&[&str], _) = match kit {
        Kit::Rust => (
            &["crates/cs-mod-sdk/src", "crates/cs-mod-sdk/src/live"],
            "rs",
        ),
        Kit::Cpp => (&["sdk/cpp", "sdk/cpp/live"], "hpp"),
        Kit::Go => (&["sdk/go/cs16mod"], "go"),
    };
    let mut files = Vec::new();
    for folder in folders {
        files.extend(super::files_in(&root.join(folder), ending)?);
    }
    // `cs16_mod.h`: what the C++ kit is made of, for plugins in C.
    if kit == Kit::Cpp {
        files.push(root.join("sdk/cpp/cs16_mod.h"));
    }
    files.retain(|file| {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        !matches!(&*name, "mock.rs" | "wasm_bridge.rs" | "template.rs")
    });
    let mut sources = Vec::new();
    for file in &files {
        let text = super::read_text(file)?;
        let module = file.file_stem().unwrap_or_default().to_string_lossy();
        sources.push((module.into_owned(), text));
    }
    Ok(scan(kit, &sources))
}

fn scan(kit: Kit, sources: &[(String, String)]) -> Vec<SdkFn> {
    let mut all = Vec::new();
    for (file, (module, text)) in sources.iter().enumerate() {
        let source = Source::new(text, kit);
        let mut scan = Scan {
            source: &source,
            kit,
            // The files of a Go package see each other.
            file: if kit == Kit::Go { 0 } else { file },
            out: &mut all,
        };
        match kit {
            Kit::Rust => scan.rust(0..text.len(), "", module, false),
            Kit::Cpp => {
                scan.cpp(0..text.len(), "", "", true);
                scan.defines();
            }
            Kit::Go => scan.go(),
        }
    }
    follow_helpers(&mut all);
    all.retain(|f| f.public);
    all
}

/// What a function calls through helpers that a plugin cannot call itself.
fn follow_helpers(all: &mut [SdkFn]) {
    for _ in 0..3 {
        let mut helpers: BTreeMap<(usize, String), BTreeSet<String>> = BTreeMap::new();
        for f in all.iter().filter(|f| !f.public) {
            let calls = helpers.entry((f.file, f.name.clone())).or_default();
            calls.extend(f.calls.iter().cloned());
        }
        for f in all.iter_mut() {
            let used = f.uses.iter().map(|name| (f.file, name.clone()));
            let more: Vec<_> = used.filter_map(|key| helpers.get(&key)).flatten().collect();
            f.calls.extend(more.into_iter().cloned());
        }
    }
}

/// A file, and the same text with spaces for comments and what stands in strings.
pub struct Source<'a> {
    pub text: &'a str,
    pub code: String,
}

impl<'a> Source<'a> {
    pub fn new(text: &'a str, kit: Kit) -> Self {
        let mut code = mask(text, kit);
        if kit == Kit::Cpp {
            code = without_directives(&code);
        }
        Self { text, code }
    }

    /// Where the bracket at `open` closes.
    pub fn closing(&self, open: usize) -> Option<usize> {
        let mut deep = 0;
        for (at, byte) in self.code.bytes().enumerate().skip(open) {
            match byte {
                b'{' | b'(' | b'[' => deep += 1,
                b'}' | b')' | b']' => {
                    deep -= 1;
                    if deep == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The strings in a part of the file.
    pub fn strings(&self, span: Span) -> Vec<&'a str> {
        let quotes: Vec<usize> = self.code[span.clone()]
            .match_indices('"')
            .map(|(at, _)| span.start + at)
            .collect();
        let pairs = quotes.chunks(2).filter(|pair| pair.len() == 2);
        pairs.map(|pair| &self.text[pair[0] + 1..pair[1]]).collect()
    }
}

/// Rust, C++ and Go are alike enough: `//`, `/* */`, strings and letters in quotes.
fn mask(text: &str, kit: Kit) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let after = |start: usize, end: &str| {
            let found = text.get(start..).and_then(|rest| rest.find(end));
            found.map_or(bytes.len(), |found| start + found + end.len())
        };
        let end = if rest.starts_with(b"//") {
            at + rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len())
        } else if rest.starts_with(b"/*") {
            after(at + 2, "*/")
        } else if rest[0] == b'`' && kit == Kit::Go {
            after(at + 1, "`")
        } else if rest.starts_with(b"r#\"") && kit == Kit::Rust {
            after(at + 3, "\"#")
        } else if rest[0] == b'"'
            || rest[0] == b'\'' && (kit != Kit::Rust || is_rust_letter(&text[at + 1..]))
        {
            quoted(bytes, at)
        } else {
            at += 1;
            continue;
        };
        // The double quotes stay, so that a string can be found again.
        let inside = if rest[0] == b'"' && end > at + 1 {
            at + 1..end - 1
        } else {
            at..end
        };
        for byte in &mut out[inside] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        at = end.max(at + 1);
    }
    String::from_utf8(out).expect("letters are only replaced whole")
}

/// `'x'` or `'\n'`, and not the lifetime `'a`.
fn is_rust_letter(after: &str) -> bool {
    let mut chars = after.chars();
    chars.next() == Some('\\') || chars.next() == Some('\'')
}

/// The end of the string or letter that begins at `start`.
fn quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b if b == quote => return at + 1,
            b'\n' if quote == b'\'' => return at,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// `#include` and `#define` with the lines that go on after `\`.
fn without_directives(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut inside = false;
    for line in code.split_inclusive('\n') {
        inside |= line.trim_start().starts_with('#');
        if inside {
            out.extend(line.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
        } else {
            out.push_str(line);
        }
        inside &= line.trim_end().ends_with('\\');
    }
    out
}

struct Scan<'a> {
    source: &'a Source<'a>,
    kit: Kit,
    file: usize,
    out: &'a mut Vec<SdkFn>,
}

pub type Span = std::ops::Range<usize>;

/// `head { body }` or `head;`
struct Item {
    head: Span,
    body: Span,
    next: usize,
}

impl<'a> Scan<'a> {
    /// The next item in `span`, which begins where nothing is open.
    fn item(&self, span: &Span) -> Option<Item> {
        let code = self.source.code.as_bytes();
        let blank = |b: &u8| b.is_ascii_whitespace() || *b == b';' || *b == b'}';
        let start = span.start + code[span.clone()].iter().position(|b| !blank(b))?;
        let mut open = 0;
        for (at, byte) in code.iter().enumerate().take(span.end).skip(start) {
            match byte {
                b'(' | b'[' => open += 1,
                b')' | b']' => open -= 1,
                b';' if open == 0 => {
                    return Some(Item {
                        head: start..at,
                        body: at..at,
                        next: at + 1,
                    });
                }
                b'{' if open == 0 => {
                    let end = self.source.closing(at)?;
                    return Some(Item {
                        head: start..at,
                        body: at + 1..end,
                        next: end + 1,
                    });
                }
                _ => {}
            }
        }
        None
    }

    fn rust(&mut self, mut span: Span, owner: &str, module: &str, in_trait: bool) {
        let source = self.source;
        while let Some(mut item) = self.item(&span) {
            // Attributes stand in front.
            while source.code[item.head.clone()].starts_with('#') {
                let rest = &source.code[item.head.clone()];
                let Some(end) = rest.find(']') else { break };
                let left = rest[end + 1..].trim_start().len();
                item.head.start = item.head.end - left;
            }
            let head = source.code[item.head.clone()].trim();
            let words = head.strip_prefix("pub ").unwrap_or(head).trim_start();
            let words = words.strip_prefix("const ").unwrap_or(words);
            if words.starts_with("impl") && !head.contains(" for ") {
                let owner = generic_free(words.trim_start_matches("impl"));
                self.rust(item.body.clone(), &owner, module, false);
            } else if let Some(rest) = words.strip_prefix("trait ") {
                self.rust(item.body.clone(), identifier(rest), module, true);
            } else if let Some(rest) = words.strip_prefix("fn ") {
                let name = identifier(rest).to_string();
                let public = in_trait || head.starts_with("pub ");
                let f = self.function(&item, owner, module, name, public);
                if f.owner == "HostBridge" {
                    f.calls.insert(f.name.clone());
                }
            } else if words.starts_with("reads!") {
                self.rust_reads(&item.body, module);
            }
            span.start = item.next;
        }
    }

    /// `name: "live" -> Type;` makes a method that asks for one value of a player.
    fn rust_reads(&mut self, body: &Span, module: &str) {
        for line in self.source.text[body.clone()].lines() {
            let parts = line.trim().split_once(": \"").and_then(|(name, rest)| {
                let (live, ty) = rest.trim_end_matches(';').split_once("\" -> ")?;
                Some((name, live, ty))
            });
            let Some((name, live, ty)) = parts else {
                continue;
            };
            let line = format!("pub fn {name}(self, host: &mut impl HostBridge) -> Answer<{ty}>");
            let f = self.simple(name, wrap(&line), live, true);
            f.owner = "Player".into();
            f.path = module.into();
        }
    }

    fn cpp(&mut self, mut span: Span, owner: &str, path: &str, mut public: bool) {
        let source = self.source;
        while let Some(mut item) = self.item(&span) {
            // `public:` and `private:`
            loop {
                let head = &source.code[item.head.clone()];
                let label = ["public:", "private:", "protected:"]
                    .into_iter()
                    .find(|label| head.starts_with(label));
                let Some(label) = label else { break };
                public = label == "public:";
                let left = head[label.len()..].trim_start().len();
                item.head.start = item.head.end - left;
            }
            let head = &source.code[item.head.clone()];
            let words: Vec<&str> = head.split_whitespace().collect();
            let kinds = ["namespace", "class", "struct", "enum", "extern", "using"];
            let at = words.iter().position(|w| kinds.contains(w));
            let kind = at.map(|at| (words[at], words.get(at + 1).copied().unwrap_or("")));
            match kind {
                Some(("namespace", name)) => {
                    let inside = match path {
                        _ if name == "cs16" => String::new(),
                        "" => name.to_string(),
                        path => format!("{path}::{name}"),
                    };
                    self.cpp(item.body.clone(), "", &inside, name != "detail");
                }
                Some(("extern", _)) if head.trim_end().ends_with('"') => {
                    self.cpp(item.body.clone(), owner, path, public);
                }
                Some((kind @ ("class" | "struct"), name)) if !head.contains('(') => {
                    self.cpp(item.body.clone(), identifier(name), path, kind == "struct");
                }
                Some(_) if !head.contains('(') => {}
                _ => self.cpp_function(&item, owner, path, public),
            }
            span.start = item.next;
        }
    }

    fn cpp_function(&mut self, item: &Item, owner: &str, path: &str, public: bool) {
        let head = &self.source.code[item.head.clone()];
        let imported = head.starts_with("CS16_IMPORT(");
        let from = match head.find(')') {
            Some(end) if imported => end + 1,
            _ => 0,
        };
        let Some(open) = head[from..].find('(').map(|at| at + from) else {
            return;
        };
        let before = head[..open].trim_end();
        let name = before.rsplit(|c: char| !is_word(c)).next().unwrap_or("");
        if name.is_empty() || before.contains('=') || before.contains("operator") {
            return;
        }
        let f = self.function(item, owner, path, name.to_string(), public);
        if imported {
            f.calls
                .insert(f.name.trim_start_matches("cs16_").to_string());
            let line = f.signature.split_once(')').map_or("", |(_, rest)| rest);
            f.signature = line.trim().to_string();
        }
    }

    /// Macros that a plugin writes at the top of its file: `CS16_ON_HOOK(...)`.
    fn defines(&mut self) {
        for line in self.source.text.lines() {
            let head = line.strip_prefix("#define CS16_");
            let Some(rest) = head.and_then(|rest| rest.get(..=rest.find(')')?)) else {
                continue;
            };
            let name = identifier(rest);
            if name.starts_with("ON_") || name == "PLUGIN_INFO" {
                let call = format!("macro:{name}");
                self.simple(&format!("CS16_{name}"), format!("CS16_{rest}"), &call, true);
            }
        }
    }

    fn go(&mut self) {
        let source = self.source;
        let mut lines = source.text.lines();
        while let Some(line) = lines.next() {
            if let Some(import) = line.strip_prefix("//go:wasmimport cs16_mod ")
                && let Some(name) = lines.next().and_then(|l| l.strip_prefix("func "))
            {
                self.simple(identifier(name), String::new(), import.trim(), false);
            }
        }
        // Go ends a statement with its line, so only what begins a line counts.
        let mut from = 0;
        while let Some(at) = source.code[from..].find("\nfunc ") {
            let start = from + at + 1;
            from = start;
            let Some(brace) = self.go_body(start) else {
                continue;
            };
            let Some(end) = source.closing(brace) else {
                continue;
            };
            let head = &source.code[start + "func ".len()..brace];
            let (owner, rest) = match head.strip_prefix('(').and_then(|r| r.split_once(')')) {
                Some((receiver, rest)) => {
                    let ty = receiver.split_whitespace().next_back().unwrap_or("");
                    (ty.trim_start_matches('*'), rest.trim_start())
                }
                None => ("", head),
            };
            let name = identifier(rest).to_string();
            let public = name.starts_with(|c: char| c.is_ascii_uppercase());
            let item = Item {
                head: start..brace,
                body: brace + 1..end,
                next: end,
            };
            self.function(&item, owner, "", name, public);
            from = end;
        }
    }

    /// The bracket that begins the body of the function at `start`; one without a body ends with
    /// its line.
    fn go_body(&self, start: usize) -> Option<usize> {
        let mut open = 0;
        for (at, byte) in self.source.code.bytes().enumerate().skip(start) {
            match byte {
                b'(' | b'[' => open += 1,
                b')' | b']' => open -= 1,
                b'{' if open == 0 => return Some(at),
                b'\n' if open == 0 => return None,
                _ => {}
            }
        }
        None
    }

    /// A function that is not read from its text.
    fn simple(&mut self, name: &str, signature: String, call: &str, public: bool) -> &mut SdkFn {
        self.out.push(SdkFn {
            owner: String::new(),
            path: String::new(),
            name: name.to_string(),
            signature,
            calls: BTreeSet::from([call.to_string()]),
            public,
            uses: BTreeSet::new(),
            file: self.file,
        });
        self.out.last_mut().expect("just pushed")
    }

    /// A function with the names that stand in its body.
    fn function(
        &mut self,
        item: &Item,
        owner: &str,
        path: &str,
        name: String,
        public: bool,
    ) -> &mut SdkFn {
        let mut head = &self.source.text[item.head.clone()];
        // The members that a C++ constructor sets.
        if self.kit == Kit::Cpp
            && let Some(at) = self.source.code[item.head.clone()].find(") :")
        {
            head = &head[..=at];
        }
        let code = &self.source.code[item.body.clone()];
        let strings = self.source.strings(item.body.clone());
        let mut calls: BTreeSet<String> = strings.into_iter().map(str::to_string).collect();
        let mut uses = BTreeSet::new();
        for word in code.split(|c| !is_word(c)).filter(|w| !w.is_empty()) {
            match word.strip_prefix("cs16_") {
                Some(name) => calls.insert(name.to_string()),
                None => uses.insert(word.to_string()),
            };
        }
        for part in code.split("VfxOp::").skip(1) {
            calls.insert(format!("VfxOp::{}", identifier(part)));
        }
        for part in code.split("host").skip(1) {
            if let Some(rest) = part.trim_start().strip_prefix('.') {
                calls.insert(identifier(rest.trim_start()).to_string());
            }
        }
        self.out.push(SdkFn {
            owner: owner.to_string(),
            path: path.to_string(),
            name,
            signature: tidy(head).replace(" _", " ").replace("(_", "("),
            calls,
            public,
            uses,
            file: self.file,
        });
        self.out.last_mut().expect("just pushed")
    }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn identifier(text: &str) -> &str {
    let end = text.find(|c| !is_word(c)).unwrap_or(text.len());
    &text[..end]
}

/// `<H: X> Zone<H>` is `Zone`.
fn generic_free(text: &str) -> String {
    let mut open = 0;
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '<' => open += 1,
            '>' => open -= 1,
            c if open == 0 => out.push(c),
            _ => {}
        }
    }
    identifier(out.trim()).to_string()
}

/// One line with one space between words, or one line for each parameter if that is too long.
fn tidy(head: &str) -> String {
    let lines = head
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""));
    let mut out = String::new();
    for word in lines.flat_map(str::split_whitespace) {
        if !out.is_empty() && !out.ends_with(['(', '[']) {
            out.push(' ');
        }
        out.push_str(word);
    }
    for (from, to) in [(" )", ")"), (",)", ")"), (" ,", ",")] {
        out = out.replace(from, to);
    }
    wrap(out.trim_start_matches("inline ").trim())
}

/// Breaks a signature that is wider than the page at its parameters.
pub fn wrap(line: &str) -> String {
    const WIDE: usize = 80;
    if line.len() <= WIDE {
        return line.to_string();
    }
    let Some((open, close)) = parameters(line) else {
        return line.to_string();
    };
    let parts = super::stub::split_top(&line[open + 1..close], ',');
    let parts: Vec<_> = parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return line.to_string();
    }
    let inside: Vec<_> = parts.iter().map(|part| format!("    {part},")).collect();
    let head = &line[..=open];
    format!("{head}\n{}\n{}", inside.join("\n"), &line[close..])
}

/// The brackets around the parameters: the first round ones that are no Go receiver.
fn parameters(line: &str) -> Option<(usize, usize)> {
    let from = match line.find(')') {
        Some(end) if line.starts_with("func (") => end + 1,
        _ => 0,
    };
    let open = from + line[from..].find('(')?;
    let close = open + 1 + super::stub::closing(&line[open + 1..])?;
    Some((open, close))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(kit: Kit, text: &str) -> Vec<SdkFn> {
        scan(kit, &[("zones".to_string(), text.to_string())])
    }

    fn find<'a>(all: &'a [SdkFn], owner: &str, name: &str) -> &'a SdkFn {
        let found = all.iter().find(|f| f.owner == owner && f.name == name);
        found.unwrap_or_else(|| panic!("{owner}.{name} in {all:#?}"))
    }

    fn calls(f: &SdkFn, name: &str) -> bool {
        f.calls.contains(name)
    }

    #[test]
    fn rust_functions_are_found_with_what_they_call() {
        let all = one(
            Kit::Rust,
            r##"
/// Text { with a brace.
#[derive(Debug)]
pub struct Zone(pub &'static str);

impl Zone {
    /// A round place.
    #[allow(clippy::too_many_arguments)]
    pub fn add_round(
        self,
        host: &mut impl Host, // "no"
        center: [f32; 3],
    ) -> Answer<i64> {
        let quote = '"';
        ask(host, "zone_add_round", &[self.0.into(), center.into()])
    }
    fn hidden(self) { ask(host, "zone_hidden") }
    pub fn seen(self) { self.hidden() }
}

impl From<Zone> for LiveValue { fn from(x: Zone) -> Self { ask("no") } }

pub fn set_health(host: &mut impl HostBridge) -> i32 { host.player_set_health(1) }

reads! {
    /// Its id.
    userid: "player_userid" -> i32;
}

pub trait HostBridge { fn player_set_nvg(&mut self, _has: bool) -> i32 { 0 } }
"##,
        );
        assert_eq!(all.len(), 5, "{all:#?}");
        let add = find(&all, "Zone", "add_round");
        assert_eq!(
            add.signature,
            "pub fn add_round(self, host: &mut impl Host, center: [f32; 3]) -> Answer<i64>"
        );
        assert!(calls(add, "zone_add_round"));
        assert!(calls(find(&all, "Zone", "seen"), "zone_hidden"));
        assert!(calls(find(&all, "", "set_health"), "player_set_health"));
        assert!(calls(find(&all, "Player", "userid"), "player_userid"));
        let nvg = find(&all, "HostBridge", "player_set_nvg");
        assert!(calls(nvg, "player_set_nvg"));
    }

    #[test]
    fn cpp_functions_are_found_with_what_they_call() {
        let all = one(
            Kit::Cpp,
            r##"
#pragma once
#define CS16_ON_CHAT(trigger_lit, fn_name) \
    static void broken( {
namespace cs16 {
struct Zone {
    StrView name;
    explicit Zone(StrView n) : name(n) { live::Answer("zone_open"); }
    bool show(Player player, Vec3 color = {0, 255, 0}) const {
        return live::Answer("zone_show", args()).ok;
    }
    live::Answer time() const { return {"zone_time", args()}; }
private:
    int hidden() const { return live::Answer("zone_hidden").ok; }
};
namespace vfx {
inline int32_t sparks(Vec3 origin) { return cs16_vfx_sparks(origin.x); }
} // namespace vfx
}
extern "C" {
CS16_IMPORT("player_set_nvg")
int32_t cs16_player_set_nvg(int32_t slot, int32_t has);
}
"##,
        );
        let show = find(&all, "Zone", "show");
        assert_eq!(
            show.signature,
            "bool show(Player player, Vec3 color = {0, 255, 0}) const"
        );
        assert!(calls(show, "zone_show"));
        let new = find(&all, "Zone", "Zone");
        assert_eq!(new.signature, "explicit Zone(StrView n)");
        assert!(calls(find(&all, "Zone", "time"), "zone_time"));
        assert!(!all.iter().any(|f| f.name == "hidden"));
        let sparks = find(&all, "", "sparks");
        assert_eq!(sparks.path, "vfx");
        assert_eq!(sparks.signature, "int32_t sparks(Vec3 origin)");
        let raw = find(&all, "", "cs16_player_set_nvg");
        assert!(calls(raw, "player_set_nvg"));
        assert_eq!(
            raw.signature,
            "int32_t cs16_player_set_nvg(int32_t slot, int32_t has)"
        );
        let on = find(&all, "", "CS16_ON_CHAT");
        assert_eq!(on.signature, "CS16_ON_CHAT(trigger_lit, fn_name)");
    }

    #[test]
    fn go_functions_are_found_with_what_they_call() {
        let all = one(
            Kit::Go,
            r#"package cs16mod

//go:wasmimport cs16_mod player_set_nvg
func rawPlayerSetNvg(slot, has int32) int32

func (z Zone) AddRound(center Vec3, radius, height float32) (int64, error) {
	return liveAs[int64]("zone_add_round", z.Name, center)
}

func (p *Player) SetNVG(has bool) int32 { return rawPlayerSetNvg(p.Slot, boolArg(has)) }

func readWith(call string) string { return "file_read" }

func ReadFile(path string) string { return readWith(path) }
"#,
        );
        assert_eq!(all.len(), 3, "{all:#?}");
        let add = find(&all, "Zone", "AddRound");
        assert!(calls(add, "zone_add_round"));
        assert_eq!(
            add.signature,
            "func (z Zone) AddRound(center Vec3, radius, height float32) (int64, error)"
        );
        assert!(calls(find(&all, "Player", "SetNVG"), "player_set_nvg"));
        assert!(calls(find(&all, "", "ReadFile"), "file_read"));
    }

    #[test]
    fn a_wide_signature_has_a_line_for_each_parameter() {
        let wide = format!("fn long(first: i32, second: {}) -> bool", "x".repeat(80));
        let wrapped = wrap(&wide);
        let lines: Vec<_> = wrapped.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[1], "    first: i32,");
        assert_eq!(lines[3], ") -> bool");
    }
}
