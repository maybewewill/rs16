//! The page for who comes from AMX Mod X: every name of its include files, and what to use here.
//! The source is the table in `docs/dev/plugin-core.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use serde::Deserialize;

use super::entries::{Entry, Sort};
use super::markdown::cells;
use super::page::{self, Page, code_block, escape};
use super::reference::{Reference, hook_name};
use super::topics::is_hook;

/// A native, forward, stock or hook of AMX Mod X.
pub struct Name {
    pub include: String,
    pub name: String,
    /// `have`, `language`, `tier 2`, `other way`, `no use` or `other game`.
    pub status: String,
    /// What the table says to use, with `code`.
    pub with_us: String,
    /// The entry of the reference that does the same.
    pub key: Option<String>,
}

/// The names of an include whose row says "all".
#[derive(Deserialize)]
struct All {
    names: Vec<String>,
    /// Operators have no name of their own; the table counts them.
    #[serde(default)]
    operators: usize,
}

pub fn read(root: &Path, reference: &Reference) -> Result<Vec<Name>, String> {
    let table = super::read_text(&root.join("docs/dev/plugin-core.md"))?;
    let all = super::read_text(&root.join("docs/api/amxx-names.toml"))?;
    let all: BTreeMap<String, All> =
        toml::from_str(&all).map_err(|e| format!("amxx-names.toml: {e}"))?;
    let mut names = includes(&table, &all)?;
    names.extend(hooks(&table));
    let hand = super::read_text(&root.join("docs/api/amxx-links.toml"))?;
    let hand: BTreeMap<String, Vec<String>> =
        toml::from_str(&hand).map_err(|e| format!("amxx-links.toml: {e}"))?;
    link(&mut names, &hand, reference)?;
    Ok(names)
}

/// The table "Include | Natives, forwards, stocks | Number | Status | With us".
fn includes(table: &str, all: &BTreeMap<String, All>) -> Result<Vec<Name>, String> {
    let rows = table
        .lines()
        .skip_while(|l| !l.starts_with("| Include |"))
        .skip(2);
    let mut names = Vec::new();
    let mut include = String::new();
    for row in rows.take_while(|l| l.starts_with('|')) {
        let cells = cells(row);
        let [first, list, number, status, with_us] = &cells[..] else {
            return Err(format!("plugin-core.md: five cells expected in {row}"));
        };
        if !first.is_empty() {
            include = first.replace('`', "");
        }
        if status == "other game" {
            continue;
        }
        let mut operators = 0;
        let list: Vec<String> = if list == "all" {
            let all = all.get(&include);
            let all = all.ok_or_else(|| format!("amxx-names.toml has no [{include}]"))?;
            operators = all.operators;
            all.names.clone()
        } else {
            list.split(',').map(|n| n.trim().to_string()).collect()
        };
        if number.parse() != Ok(list.len() + operators) {
            return Err(format!(
                "{include}: {} names and not {number}: {row}",
                list.len()
            ));
        }
        names.extend(list.into_iter().map(|name| Name {
            include: include.clone(),
            name,
            status: status.clone(),
            with_us: with_us.clone(),
            key: None,
        }));
    }
    Ok(names)
}

/// The tables "Hook | Names of `FM_`" and the like.
fn hooks(table: &str) -> Vec<Name> {
    let mut names = Vec::new();
    let mut now: Option<(&str, &str, &str)> = None;
    for line in table.lines() {
        let cells = cells(line);
        match &cells[..] {
            [what, kind] if line.starts_with('|') && kind.starts_with("Names of `") => {
                let prefix = kind["Names of `".len()..].trim_end_matches('`');
                let prefix = if prefix == "FM_" { "FM_" } else { "Ham_" };
                let (status, note) = match what.as_str() {
                    "Hook" => ("have", ""),
                    "Another way" => ("other way", ""),
                    _ if prefix == "FM_" => ("have", ", which hears a part of it"),
                    _ => ("have", ""),
                };
                now = Some((prefix, status, note));
            }
            [ours, list] if line.starts_with('|') && !list.starts_with("---") => {
                let Some((prefix, status, note)) = now else {
                    continue;
                };
                let hook = if status == "have" { "hook " } else { "" };
                names.extend(list.split(',').map(|name| Name {
                    include: if prefix == "FM_" {
                        "fakemeta_const".into()
                    } else {
                        "ham_const".into()
                    },
                    name: format!("{prefix}{}", name.trim()),
                    status: status.into(),
                    with_us: format!("{hook}{ours}{note}"),
                    key: None,
                }));
            }
            _ if !line.starts_with('|') => now = None,
            _ => {}
        }
    }
    names
}

/// Finds the entry for each name: first the ones whose text names it, then those that the table
/// names. `docs/api/amxx-links.toml` has the last word.
fn link(
    names: &mut [Name],
    by_hand: &BTreeMap<String, Vec<String>>,
    reference: &Reference,
) -> Result<(), String> {
    let mut said: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in &reference.entries {
        for name in &entry.doc.amxx {
            said.entry(name).or_default().push(entry);
        }
    }
    let known: BTreeSet<String> = names.iter().map(|n| n.name.clone()).collect();
    let mut hand = BTreeMap::new();
    for (key, natives) in by_hand {
        if reference.of(key).is_none() {
            return Err(format!(
                "amxx-links.toml: {key} is no entry of the reference"
            ));
        }
        for native in natives {
            if !known.contains(native) || hand.insert(native, key).is_some() {
                return Err(format!(
                    "amxx-links.toml: {native} is unknown or there twice"
                ));
            }
        }
    }
    for name in names.iter_mut() {
        if matches!(name.status.as_str(), "no use" | "tier 2") {
            continue;
        }
        let same = said_names(&name.name);
        let said = same.iter().find_map(|n| said.get(n.as_str()));
        name.key = if let Some(key) = hand.get(&name.name) {
            Some((*key).clone())
        } else if let Some(entries) = said {
            best(&name.name, entries).map(|b| b.1.key.clone())
        } else if name.status == "language" {
            None
        } else {
            let ours: Vec<&Entry> = codes(&name.with_us)
                .filter_map(|code| resolve(code, reference))
                .collect();
            let fits = best(&name.name, &ours).filter(|b| b.0 >= SAME_WORD);
            let first = ours.iter().find(|e| !is_all_of_something(e));
            let class = ours.first().filter(|_| name.status == "have");
            let ours = fits.map(|b| b.1).or(first.copied()).or(class.copied());
            ours.map(|e| e.key.clone())
        };
    }
    Ok(())
}

/// The names under which a docstring may have a native: `fm_set_user_health` of a stock include
/// does what `set_user_health` does, and `DF_Think` is the call of what `FM_Think` hears.
fn said_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if let Some(name) = name.strip_prefix("fm_") {
        names.push(name.to_string());
        names.push(format!("cs_{name}"));
    }
    names
}

/// `Player` with its hundred fields answers nothing by itself.
fn is_all_of_something(entry: &Entry) -> bool {
    matches!(entry.key.as_str(), "Player" | "Entity" | "Weapon")
}

/// The entry that fits a native best, the first of equal ones.
fn best<'a>(native: &str, entries: &[&'a Entry]) -> Option<(i32, &'a Entry)> {
    let ranked = entries.iter().map(|entry| (rank(native, entry), *entry));
    ranked.reduce(|best, next| if next.0 > best.0 { next } else { best })
}

const SAME_WORD: i32 = 10;

/// How well an entry fits a native: a word in common counts most, then functions before fields.
fn rank(native: &str, entry: &Entry) -> i32 {
    let native_words = words(native);
    let own = words(entry.title.rsplit('.').next().unwrap_or(&entry.title));
    let common = own.iter().filter(|w| native_words.contains(w)).count() as i32;
    let more = own.len() as i32 - common;
    let object = entry.key.split('.').next().unwrap_or("");
    let fits = match object {
        "Player" => native.contains("user") || native.contains("player"),
        "Entity" => native.contains("ent"),
        _ => false,
    };
    let sort = match entry.sort {
        Sort::Function => 3,
        Sort::Field => 2,
        Sort::Class => 1,
        Sort::Constant => 0,
    };
    common * SAME_WORD - more * 2 + i32::from(fits) * 4 + sort
}

/// `cs_get_user_money` has the words `money`; `get`, `set` and the like say nothing.
fn words(name: &str) -> Vec<String> {
    let letters = name.split(|c: char| !c.is_ascii_alphanumeric());
    let letters = letters.map(str::to_ascii_lowercase);
    let empty = [
        "", "get", "set", "user", "cs", "is", "player", "mod", "entity", "e", "fm", "ham",
    ];
    letters.filter(|w| !empty.contains(&w.as_str())).collect()
}

/// The `code` in a text.
pub fn codes(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

/// What the table names, also in its short forms: `gravity`, `e.hostage()`, `set_info`.
pub fn resolve<'a>(code: &str, reference: &'a Reference) -> Option<&'a Entry> {
    let name = code.trim_start_matches('@');
    let name = name.split(['(', ' ', '=', '[']).next().unwrap_or(name);
    let hook = format!("HookId.{}", name.to_ascii_uppercase());
    let exact = |e: &&Entry| e.key == name || e.title == name || e.key == hook;
    let (owner, short) = name.split_once('.').unwrap_or(("", name));
    let owners: &[&str] = match owner {
        "e" => &["Entity", "Event"],
        "ent" | "bomb" => &["Entity"],
        "" => &["Player", "Mod", "Entity", "Event", "Cvar"],
        _ => &[],
    };
    let of = |owner: &&str| reference.of(&format!("{owner}.{short}"));
    let exact = reference.entries.iter().find(exact);
    exact.or_else(|| owners.iter().find_map(of))
}

pub fn page(names: &[Name], reference: &Reference) -> Page {
    let count = |status: &str| names.iter().filter(|n| n.status == status).count();
    let mut main = format!(
        "<h1>From AMX Mod X</h1>\n<p>Every native, forward and stock of the AMX Mod X include \
         files, with the hooks of Fakemeta and Ham Sandwich, and what does the same here. {} of \
         the {} names have an answer in a plugin of this server or in its language.</p>\n",
        count("have") + count("language") + count("other way"),
        names.len(),
    );
    main.push_str(HOW);
    main.push_str(&code_block(
        "bash",
        "cs-server --gamedir C:/hl --map de_dust2 --amxx-dir C:/hl/cstrike/addons/amxmodx",
    ));
    main.push_str(MORE);
    let _ = write!(
        main,
        "<p><input class=\"filter\" type=\"search\" data-table=\"names\" placeholder=\"Filter, for \
         example: set_user_health\" aria-label=\"Filter the table\"> <small id=\"names-count\">{} \
         names</small></p>\n<table id=\"names\"><thead><tr><th>AMX Mod X</th><th>Include</th>\
         <th>Here</th><th>How</th></tr></thead><tbody>\n",
        names.len()
    );
    let mut ids = BTreeSet::new();
    for name in names {
        // Some names are in two includes.
        let id = if ids.insert(&name.name) {
            format!(" id=\"{}\"", escape(&name.name))
        } else {
            String::new()
        };
        let entry = name.key.as_ref().and_then(|key| reference.of(key));
        let here = match (entry, name.status.as_str()) {
            (Some(entry), _) => format!(
                "<a href=\"{}\"><code>{}</code></a>",
                reference.places[&entry.key],
                escape(&title(entry))
            ),
            (None, "have") => "yes".into(),
            (None, "language") => "the language".into(),
            (None, "other way") => "another way".into(),
            (None, "tier 2") => "missing".into(),
            (None, _) => "not needed".into(),
        };
        let how = match entry {
            Some(entry) => reference.line(entry.doc.first_sentence(), "", &entry.id),
            None => how(&name.with_us),
        };
        let _ = writeln!(
            main,
            "<tr{id}><td><code>{}</code></td><td>{}</td><td>{here}</td><td>{how}</td></tr>",
            escape(&name.name),
            escape(&name.include),
        );
    }
    main.push_str("</tbody></table>\n");
    Page {
        path: "amxx.html".into(),
        title: "AMX Mod X natives and what to use here".into(),
        about: "Every native, forward and stock of AMX Mod X and the function of ReStrike that \
                does the same. How to run existing .amxx plugins."
            .into(),
        side: String::new(),
        main,
        toc: page::toc(&[
            ("run".into(), "Run your .amxx plugins".into(), true),
            ("move".into(), "Write them anew".into(), true),
            (
                "source".into(),
                "Which names does my plugin use?".into(),
                true,
            ),
            ("all".into(), "All names".into(), true),
        ]),
    }
}

/// `player.health`, or `hook player_spawn`.
pub fn title(entry: &Entry) -> String {
    if is_hook(entry) {
        format!("hook {}", hook_name(entry))
    } else {
        entry.title.clone()
    }
}

/// The words of the table with `code`; links are in the column beside it.
fn how(text: &str) -> String {
    let mut out = String::new();
    for (number, part) in text.split('`').enumerate() {
        let part = escape(part);
        match number % 2 {
            0 => out.push_str(&part),
            _ => _ = write!(out, "<code>{part}</code>"),
        }
    }
    out
}

const HOW: &str = r#"<h2 id="run">Run your .amxx plugins</h2>
<p>The server runs compiled <code>.amxx</code> plugins as they are. Give it your AMX Mod X folder, with its <code>configs</code>, <code>plugins</code> and <code>data</code>:</p>
"#;

const MORE: &str = r##"<p>Most plugins need nothing else. A plugin that needs <code>mysql</code>, <code>sqlx</code>, <code>sockets</code> or <code>geoip</code> is not loaded, and the log says why. <a href="guide/amxx-plugins.html">What differs from the original</a> lists the details.</p>
<h2 id="move">Write them anew</h2>
<p>There is no tool that turns a <code>.sma</code> file into a plugin of another language by itself: only a person or an AI that reads the plugin can do that. The <a href="ai.html">AI prompt</a> works well for it. Paste your <code>.sma</code> under it and write "Do the same as this AMX Mod X plugin".</p>
<h2 id="source">Which names does my plugin use?</h2>
<p>Paste a <code>.sma</code> file. The table below then shows only the names in it. The text stays on your computer.</p>
<p><textarea class="filter" data-names="names" rows="6" spellcheck="false" aria-label="Source of a plugin" placeholder="#include &lt;amxmodx&gt;"></textarea></p>
<h2 id="all">All names</h2>
"##;
