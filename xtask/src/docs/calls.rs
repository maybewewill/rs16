//! Which functions of the server stand behind a name of the Python stub, and the permission they
//! need. Read from the tables of the Python side and of the server; what no table says is in
//! `docs/api/calls.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cs_mod_api::Permission;

use super::sdk::{Kit, Source, Span, identifier, is_word};

/// What the server says about one of its functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// `None` when every plugin may call it.
    pub permission: Option<String>,
    /// It can be called while the plugin is loaded.
    pub at_load: bool,
}

#[derive(Debug, Default)]
pub struct Calls {
    /// `Zone.add_round` to `zone_add_round`; a class stands for its constructor.
    pub of: BTreeMap<String, BTreeSet<String>>,
    pub live: BTreeMap<String, Live>,
    /// The older functions of the Python side ask for a permission themselves.
    pub asked: BTreeMap<String, String>,
    /// What `calls.toml` says about the permission in Python, an empty text for none.
    pub said: BTreeMap<String, String>,
    /// The names of all functions that a module can import.
    pub imports: BTreeSet<String>,
}

impl Calls {
    pub fn read(root: &Path) -> Result<Self, String> {
        let mut calls = Self {
            live: server_tables(root)?,
            imports: imports(root)?,
            ..Self::default()
        };
        for file in super::files_in(&root.join("crates/cs-mod-py/src/live"), "rs")? {
            let text = super::read_text(&file)?;
            python_table(&text, &mut calls.of);
        }
        let bindings = super::read_text(&root.join("crates/cs-mod-py/src/bindings.rs"))?;
        for (function, owner) in [
            ("call_mod_method", "Mod"),
            ("call_vfx_method", "Vfx"),
            ("call_storage_method", "Storage"),
            ("call_leaderboard_method", "Leaderboard"),
            ("call_menu_method", "Menu"),
            ("call_player_method", "Player"),
            ("set_player_attr", "Player="),
        ] {
            for (name, permission) in asked_permissions(&bindings, function)? {
                calls.asked.insert(format!("{owner}.{name}"), permission);
            }
        }
        calls.said_by_hand(root)?;
        calls.older_names();
        Ok(calls)
    }

    /// `docs/api/calls.toml`: a name of the stub and the functions behind it.
    fn said_by_hand(&mut self, root: &Path) -> Result<(), String> {
        let file = root.join("docs/api/calls.toml");
        let said: BTreeMap<String, Vec<String>> =
            toml::from_str(&super::read_text(&file)?).map_err(|e| format!("calls.toml: {e}"))?;
        let macros = super::read_text(&root.join("crates/cs-mod-macros/src/lib.rs"))?;
        for (name, mut functions) in said {
            functions.retain(|function| match function.strip_prefix("permission:") {
                Some(permission) => {
                    self.said.insert(name.clone(), permission.into());
                    false
                }
                None => true,
            });
            if let Some(permission) = self.said.get(&name)
                && !permission.is_empty()
                && Permission::parse(permission).is_none()
            {
                return Err(format!(
                    "calls.toml: {name}: there is no permission {permission}"
                ));
            }
            for function in &functions {
                let attribute = function.strip_prefix("#[").map(identifier);
                let known = self.live.contains_key(function)
                    || self.imports.contains(function)
                    || attribute.is_some_and(|a| macros.contains(&format!("pub fn {a}(")))
                    || function.starts_with("macro:")
                    || function.starts_with("sdk:");
                if !known {
                    return Err(format!("calls.toml: {name}: there is no `{function}`"));
                }
            }
            self.of.entry(name).or_default().extend(functions);
        }
        Ok(())
    }

    /// Older functions have the name of their method: `player_set_health`, `vfx_sparks`.
    fn older_names(&mut self) {
        let older = [
            ("Player", "player_"),
            ("Vfx", "vfx_"),
            ("Storage", "storage_"),
            ("Leaderboard", "leaderboard_"),
            ("Menu", "menu_"),
            ("Mod", ""),
        ];
        for full in self.asked.keys() {
            let Some((owner, name)) = full.split_once('.') else {
                continue;
            };
            let owner = owner.trim_end_matches('=');
            let Some((_, prefix)) = older.iter().find(|(o, _)| *o == owner) else {
                continue;
            };
            let guess = format!("{prefix}{name}");
            if self.imports.contains(&guess) {
                let key = format!("{owner}.{name}");
                self.of.entry(key).or_default().insert(guess);
            }
        }
    }

    /// What a plugin has to ask for to use a name of the stub, `None` for nothing.
    pub fn permission(&self, name: &str) -> Option<String> {
        if let Some(said) = self.said.get(name) {
            return Some(said.clone()).filter(|p| !p.is_empty());
        }
        let mut needed = BTreeSet::new();
        for function in self.of.get(name).into_iter().flatten() {
            if let Some(live) = self.live.get(function) {
                needed.extend(live.permission.clone());
            }
        }
        let owner_and_name = name.split_once('.');
        let write = owner_and_name.map(|(owner, name)| format!("{owner}=.{name}"));
        for key in [Some(name.to_string()), write].into_iter().flatten() {
            needed.extend(self.asked.get(&key).cloned());
        }
        needed.remove("");
        match needed.len() {
            0 => None,
            _ => Some(needed.into_iter().collect::<Vec<_>>().join(", ")),
        }
    }

    /// Reading needs nothing, writing does.
    pub fn only_to_write(&self, name: &str) -> bool {
        let functions = self.of.get(name).into_iter().flatten();
        let live: Vec<_> = functions.filter_map(|f| self.live.get(f)).collect();
        let free = live.iter().any(|f| f.permission.is_none());
        let asks = live.iter().any(|f| f.permission.is_some());
        let written = name
            .split_once('.')
            .is_some_and(|(owner, name)| self.asked.contains_key(&format!("{owner}=.{name}")));
        (free && asks) || written
    }
}

/// The names `cs16_mod.h` imports.
fn imports(root: &Path) -> Result<BTreeSet<String>, String> {
    let header = super::read_text(&root.join("sdk/cpp/cs16_mod.h"))?;
    let lines = header.lines();
    let names = lines.filter_map(|line| line.strip_prefix("CS16_IMPORT(\"")?.split('"').next());
    Ok(names.map(str::to_string).collect())
}

/// The functions in `crates/cs-mod-host/src/server_host/live/*.rs`:
/// `("zone_add", Permission::Entities, Live, |c| ...)`, or a macro that makes such a row.
fn server_tables(root: &Path) -> Result<BTreeMap<String, Live>, String> {
    let mut all = BTreeMap::new();
    for file in super::files_in(&root.join("crates/cs-mod-host/src/server_host/live"), "rs")? {
        let text = super::read_text(&file)?;
        server_table(&text, &mut all);
    }
    Ok(all)
}

fn server_table(text: &str, all: &mut BTreeMap<String, Live>) {
    let source = Source::new(text, Kit::Rust);
    // `use cs_mod_api::Permission::Menus as MenuPermission;`
    let other_name = |word: &str| {
        let before = source.code.split(&format!(" as {word};")).next()?;
        permission_name(before.rsplit("Permission::").next()?)
    };
    let tables = ["FUNCTIONS", "READS"].map(|name| (name, table(&source, name)));
    // Functions that only read need no permission, whatever stands in their row.
    let free = source.code.find("fn is_read(").and_then(|at| {
        let open = at + source.code[at..].find('{')?;
        Some(open..source.closing(open)?)
    });
    for (name, span) in tables {
        let Some(span) = span else { continue };
        let all_free = free
            .clone()
            .is_some_and(|free| source.code[free].contains(name));
        let named: BTreeSet<&str> = free
            .clone()
            .map(|free| source.strings(free).into_iter().collect())
            .unwrap_or_default();
        for row in rows(&source, span) {
            let Some(name) = source.strings(row.clone()).first().copied() else {
                continue;
            };
            let code = &source.code[row];
            // The part before the function: `(name, permission, when, |c| ...)`
            let head = code.split('|').next().unwrap_or(code);
            let words = || head.split(|c| !is_word(c)).filter(|w| !w.is_empty());
            let permission = words().find_map(|w| permission_name(w).or_else(|| other_name(w)));
            let permission = permission.unwrap_or_else(|| "entities".into());
            let live = Live {
                permission: (!all_free && !named.contains(name)).then_some(permission),
                at_load: words().any(|w| w == "Load"),
            };
            all.insert(name.to_string(), live);
        }
    }
}

/// Between the brackets of `const NAME: &[Function] = &[ ... ]`.
fn table(source: &Source<'_>, name: &str) -> Option<Span> {
    let at = source.code.find(&format!("const {name}: &[Function]"))?;
    let value = at + source.code[at..].find('=')?;
    let open = value + source.code[value..].find('[')?;
    Some(open + 1..source.closing(open)?)
}

/// The parts of a list that commas divide.
fn rows(source: &Source<'_>, span: Span) -> Vec<Span> {
    let bytes = source.code.as_bytes();
    let mut all = Vec::new();
    let (mut start, mut at) = (span.start, span.start);
    while at < span.end {
        match bytes[at] {
            b'(' | b'[' | b'{' => at = source.closing(at).unwrap_or(span.end),
            b',' => {
                all.push(start..at);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    all.push(start..span.end);
    all.retain(|row| !source.code[row.clone()].trim().is_empty());
    all
}

/// The rows of `Topic` in `crates/cs-mod-py/src/live/*.rs`.
fn python_table(text: &str, of: &mut BTreeMap<String, BTreeSet<String>>) {
    let source = Source::new(text, Kit::Rust);
    let code = &source.code;
    // Constants for names: `const CLASS: &str = "Test";`
    let constant = |name: &str| {
        let at = text.find(&format!("const {name}: &str = \""))?;
        text[at..].split('"').nth(1)
    };
    let mut owner = String::new();
    for (at, word) in words(code) {
        let after = &code[at + word.len()..];
        let args = || {
            let open = at + word.len();
            source.strings(open..source.closing(open).unwrap_or(open))
        };
        match word {
            "module" | "custom" if after.starts_with(": &[") => owner = "Mod".into(),
            "player" | "player_attrs" if after.starts_with(": &[") => owner = "Player".into(),
            "entity" if after.starts_with(": &[") => owner = "Entity".into(),
            "Class" if after.starts_with(" {") => {
                let open = at + word.len() + 1;
                let class = open..source.closing(open).unwrap_or(open);
                let inside = &code[class.clone()];
                let Some(name) = inside.find("name: ") else {
                    continue;
                };
                let named = &text[class.start + name + "name: ".len()..];
                owner = match named.strip_prefix('"') {
                    Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
                    None => constant(identifier(named)).unwrap_or("").to_string(),
                };
                if let Some(new) = inside.find("new: Some(") {
                    let function = identifier(&inside[new + "new: Some(".len()..]);
                    let calls = called_in(&source, function);
                    of.entry(owner.clone()).or_default().extend(calls);
                }
            }
            "Method" if after.starts_with('(') => {
                if let [name, live, ..] = args().as_slice() {
                    let key = format!("{owner}.{name}");
                    of.entry(key).or_default().insert((*live).to_string());
                }
            }
            "read" | "both" if after.starts_with('(') && owner == "Player" => {
                let args = args();
                if let Some((name, live)) = args.split_first() {
                    let live = live.iter().filter(|l| !l.is_empty());
                    let key = format!("Player.{name}");
                    let entry = of.entry(key).or_default();
                    entry.extend(live.map(|l| (*l).to_string()));
                }
            }
            "Attr" if after.starts_with(" {") => {
                let open = at + word.len() + 1;
                let args = source.strings(open..source.closing(open).unwrap_or(open));
                if let Some((name, live)) = args.split_first() {
                    let live = live.iter().filter(|l| !l.is_empty());
                    let entry = of.entry(format!("Player.{name}")).or_default();
                    entry.extend(live.map(|l| (*l).to_string()));
                }
            }
            _ => {}
        }
    }
    // `custom: &[("register_cvar", register_cvar), ...]`
    if let Some(at) = code.find("custom: &[") {
        let open = at + "custom: &".len();
        let span = open + 1..source.closing(open).unwrap_or(open + 1);
        for row in rows(&source, span) {
            let name = source.strings(row.clone());
            // The last word of the row, whatever stands between it and the name.
            let function = words(&code[row]).last().map_or("", |(_, word)| word);
            if let Some(name) = name.first() {
                let calls = called_in(&source, function);
                of.entry(format!("Mod.{name}")).or_default().extend(calls);
            }
        }
    }
}

/// The live calls in the body of a function: `call(vm, host, "zone_open", ...)`.
fn called_in(source: &Source<'_>, function: &str) -> Vec<String> {
    let Some(at) = source.code.find(&format!("fn {function}(")) else {
        return Vec::new();
    };
    let Some(open) = source.code[at..].find("{\n").map(|open| at + open) else {
        return Vec::new();
    };
    let body = open..source.closing(open).unwrap_or(open);
    let calls = words(&source.code[body.clone()]).filter(|(at, word)| {
        *word == "call" && source.code[body.start + at + word.len()..].starts_with('(')
    });
    let first = calls.filter_map(|(at, word)| {
        let open = body.start + at + word.len();
        let args = source.strings(open..source.closing(open)?);
        args.first().map(|name| (*name).to_string())
    });
    first.collect()
}

fn words(code: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + code[at..].find(is_word)?;
        let word = code[start..].split(|c| !is_word(c)).next()?;
        at = start + word.len();
        Some((start, word))
    })
}

/// The names a function of `bindings.rs` tells apart, and the permission each asks for: an empty
/// text for none.
fn asked_permissions(text: &str, function: &str) -> Result<Vec<(String, String)>, String> {
    let body = body_of(text, function).ok_or_else(|| format!("bindings.rs: no {function}"))?;
    // `match method {`, or `let op = match method {`
    let opens = |line: &str| {
        line.starts_with("    ")
            && !line.starts_with("     ")
            && line.contains("match ")
            && line.trim_end().ends_with('{')
    };
    let arms = body.split_inclusive('\n').find(|line| opens(line));
    let (before, arms) = arms
        .and_then(|line| body.split_once(line))
        .unwrap_or((body, ""));
    let for_all = permission_in(text, before, 0);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut arm = String::new();
    let mut finish = |names: &mut Vec<String>, arm: &mut String| {
        let own = permission_in(text, arm, 1);
        let permission = if own.is_empty() { &for_all } else { &own };
        out.extend(names.drain(..).map(|name| (name, permission.clone())));
        arm.clear();
    };
    for line in arms.lines() {
        if line.starts_with("        \"") && line.contains(" => ") {
            finish(&mut names, &mut arm);
            let before = line.split(" => ").next().unwrap_or("");
            names = before
                .split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect();
        } else if line.starts_with("        _") {
            finish(&mut names, &mut arm);
        }
        arm.push_str(line);
        arm.push('\n');
    }
    finish(&mut names, &mut arm);
    Ok(out)
}

fn body_of<'a>(text: &'a str, function: &str) -> Option<&'a str> {
    let start = text.find(&format!("\nfn {function}("))? + 1;
    let end = start + text[start..].find("\n}\n")?;
    Some(&text[start..end])
}

/// The permissions that `code` or, `deep` times, the functions it calls ask for.
fn permission_in(text: &str, code: &str, deep: usize) -> String {
    let mut found = BTreeSet::new();
    let named = code.split("Permission::").skip(1);
    found.extend(named.filter_map(|part| permission_name(identifier(part))));
    if deep > 0 {
        for (_, word) in words(code) {
            let helper = word.starts_with("emit_") || word.starts_with("show_menu_to");
            if (helper || word == "register_weapon")
                && let Some(body) = body_of(text, word)
            {
                found.extend(Some(permission_in(text, body, deep - 1)).filter(|p| !p.is_empty()));
            }
        }
    }
    found.into_iter().collect::<Vec<_>>().join(" or ")
}

/// `game_files` for `GameFiles`; `None` for a word that is no permission.
fn permission_name(variant: &str) -> Option<String> {
    let all = Permission::ALL_VARIANTS.into_iter();
    let mut named = all.filter(|p| format!("{p:?}") == variant);
    named.next().map(|p| p.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_of_the_server_gives_permissions_and_free_reads() {
        let mut all = BTreeMap::new();
        server_table(
            r#"
pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name) || matches!(name, "zone_all")
}
pub(super) const READS: &[Function] = &[
    read!("player_userid", "userid", |c, slot| Ok(1)),
];
pub(super) const FUNCTIONS: &[Function] = &[
    // "no" row
    ("zone_add", Entities, Live, |c| {
        c.other("zone_wrong", Permission::Menus)
    }),
    ("zone_open", Permission::GameFiles, Load, |c| c.open()),
    ("zone_all", Entities, Live, |c| c.all()),
    player_fn!("player_aim", "aiming_at", Traces, |c| { c.aim() }),
];
"#,
            &mut all,
        );
        let live = |permission: Option<&str>, at_load| Live {
            permission: permission.map(str::to_string),
            at_load,
        };
        assert_eq!(all.len(), 5, "{all:?}");
        assert_eq!(all["player_userid"], live(None, false));
        assert_eq!(all["zone_add"], live(Some("entities"), false));
        assert_eq!(all["zone_open"], live(Some("game_files"), true));
        assert_eq!(all["zone_all"], live(None, false));
        assert_eq!(all["player_aim"], live(Some("traces"), false));
    }

    #[test]
    fn a_topic_of_the_python_side_names_its_calls() {
        let mut of = BTreeMap::new();
        python_table(
            r#"
const CLASS: &str = "Test";
pub(super) const TOPIC: Topic = Topic {
    module: &[Method("bomb", "bomb", &[], from_live)],
    player: &[
        Method(
            "weapon",
            "player_weapon",
            &["id"],
            weapon,
        ),
    ],
    player_attrs: &[both("zoom", "player_zoom", "player_set_zoom", from_live), read("fov", "player_fov", x)],
    custom: &[("register_cvar", register_cvar)],
    classes: &[
        Class { name: "Zone", new: Some(new), methods: &[Method("add", "zone_add", &[], x)], ..Class::EMPTY },
        Class { name: CLASS, methods: &[Method("wait", "test_wait", &[], x)], ..Class::EMPTY },
    ],
};
fn register_cvar(vm: &mut PyVm) -> Result<PyVal, PyError> {
    call(vm, host, "cvar_create", &call_args)?;
}
fn new(vm: &mut PyVm) -> Result<PyVal, PyError> {
    if x { call(vm, host, "zone_open", &["a"])?; }
}
"#,
            &mut of,
        );
        let calls = |name: &str| -> Vec<&str> {
            let calls = of.get(name).unwrap_or_else(|| panic!("{name} in {of:?}"));
            calls.iter().map(String::as_str).collect()
        };
        assert_eq!(calls("Mod.bomb"), ["bomb"]);
        assert_eq!(calls("Player.weapon"), ["player_weapon"]);
        assert_eq!(calls("Player.zoom"), ["player_set_zoom", "player_zoom"]);
        assert_eq!(calls("Player.fov"), ["player_fov"]);
        assert_eq!(calls("Mod.register_cvar"), ["cvar_create"]);
        assert_eq!(calls("Zone"), ["zone_open"]);
        assert_eq!(calls("Zone.add"), ["zone_add"]);
        assert_eq!(calls("Test.wait"), ["test_wait"]);
    }

    #[test]
    fn older_functions_say_what_they_ask_for() {
        let text = r#"
fn call_x_method(vm: &mut PyVm) -> Result<PyVal, PyError> {
    match method {
        "free" => Ok(1),
        "one" | "two" => {
            require_perm(vm, h, Permission::Entities)?;
        }
        "hud" => emit_hud(vm),
        _ => Err(Permission::Menus),
    }
}

fn emit_hud(vm: &mut PyVm) -> Result<PyVal, PyError> {
    require_perm(vm, h, Permission::Messages)?;
}
"#;
        let all = asked_permissions(text, "call_x_method").expect("there");
        let all: Vec<_> = all.iter().map(|a| (a.0.as_str(), a.1.as_str())).collect();
        assert_eq!(
            all,
            [
                ("free", ""),
                ("one", "entities"),
                ("two", "entities"),
                ("hud", "messages")
            ]
        );
    }
}
