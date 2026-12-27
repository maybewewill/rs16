//! The page of the console: every variable and command, in one table.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use cs_cvar::{CVarFlags, CVarRegistry};

use super::page::{Page, breakable, escape};
use super::sdk::{Kit, Source};

pub struct Row {
    pub name: String,
    /// `None` for a command.
    pub value: Option<String>,
    kind: String,
    pub about: String,
}

/// Every variable of the registry and every command, by name.
pub fn read(root: &Path) -> Result<Vec<Row>, String> {
    let registry = CVarRegistry::new_with_defaults();
    let commands = commands(&super::read_text(&root.join("crates/cs-cvar/src/lib.rs"))?)?;
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for (key, cvar) in registry.vars().iter() {
        let mut kind = String::from("variable");
        for (flag, word) in [
            (CVarFlags::ARCHIVE, "saved"),
            (CVarFlags::SERVER, "public"),
            (CVarFlags::USERINFO, "sent to the server"),
            (CVarFlags::PROTECTED, "secret"),
            (CVarFlags::CHEAT, "needs sv_cheats 1"),
        ] {
            if cvar.flags.contains(flag) {
                let _ = write!(kind, ", {word}");
            }
        }
        let row = Row {
            name: cvar.name.clone(),
            value: Some(cvar.default_value.clone()),
            kind,
            about: cvar.description.trim().to_string(),
        };
        rows.insert(key.to_ascii_lowercase(), row);
    }
    for name in CVarRegistry::known_command_names() {
        let about = commands.get(name).cloned().unwrap_or_default();
        rows.entry(name.to_ascii_lowercase()).or_insert(Row {
            name: name.to_string(),
            value: None,
            kind: "command".into(),
            about,
        });
    }
    // The buttons (+attack) come last: nobody looks for them first.
    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by_key(|row| row.name.starts_with(['+', '-']));
    Ok(rows)
}

/// The words that the console has for each command.
fn commands(source: &str) -> Result<BTreeMap<String, String>, String> {
    let missing = || "cs-cvar: no KNOWN_COMMANDS".to_string();
    let from = source.find("const KNOWN_COMMANDS").ok_or_else(missing)?;
    let source = Source::new(source, Kit::Rust);
    let list = from + source.code[from..].find("= &[").ok_or_else(missing)? + "= &".len();
    let end = source.closing(list).ok_or_else(missing)?;
    let strings = source.strings(list..end);
    let pairs = strings.as_chunks::<2>().0.iter();
    Ok(pairs
        .map(|[name, about]| (name.to_string(), about.to_string()))
        .collect())
}

pub fn page(rows: &[Row]) -> Page {
    let commands = rows.iter().filter(|r| r.value.is_none()).count();
    let mut main = format!(
        "<h1>Console</h1>\n<p>The {} variables and {commands} commands of the console, of the game \
         and of the server. Open the console with the key <kbd>~</kbd>, or write them in a \
         <code>.cfg</code> file. A plugin reads and sets variables with <a \
         href=\"api/cvars.html\"><code>mod.get_cvar</code></a>.</p>\n\
         <p><input class=\"filter\" type=\"search\" data-table=\"all-names\" \
         placeholder=\"Filter, for example: mp_ time\" aria-label=\"Filter the table\"> \
         <small id=\"all-names-count\">{} names</small></p>\n\
         <table id=\"all-names\"><thead><tr><th>Name</th><th>Default</th><th>What it does</th>\
         <th>Kind</th></tr></thead><tbody>\n",
        rows.len() - commands,
        rows.len(),
    );
    for row in rows {
        let _ = writeln!(
            main,
            "<tr id=\"{}\"><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&row.name),
            escape(&row.name),
            breakable(&escape(row.value.as_deref().unwrap_or(""))),
            breakable(&escape(&row.about)),
            row.kind,
        );
    }
    main.push_str("</tbody></table>\n");
    main.push_str(
        "<h2 id=\"start-options\">Start options of the game</h2>\n<p>Written behind the name of the \
         program, for example <code>restrike -windowed -console +connect 127.0.0.1</code>. Those \
         of the server are in <a href=\"guide/deployment.html\">Run a server</a>.</p>\n\
         <table><thead><tr><th>Option</th><th>What it does</th></tr></thead><tbody>\n",
    );
    for (option, about) in START {
        let _ = writeln!(
            main,
            "<tr><td><code>{option}</code></td><td>{about}</td></tr>"
        );
    }
    main.push_str("</tbody></table>\n");
    Page {
        path: "cvars.html".into(),
        title: "Console variables and commands".into(),
        about: "Every console variable and command of ReStrike with its default value and what it \
                does."
            .into(),
        side: String::new(),
        main,
        toc: super::page::toc(&[
            ("all-names".into(), "Variables and commands".into(), true),
            (
                "start-options".into(),
                "Start options of the game".into(),
                true,
            ),
        ]),
    }
}

/// The start options of `crates/cs-client/src/main.rs` that a player may want.
pub const START: [(&str, &str); 14] = [
    (
        "--gamedir FOLDER",
        "the folder of Half-Life, when it is not found by itself",
    ),
    (
        "-game NAME",
        "another game folder beside <code>valve</code>, default <code>cstrike</code>",
    ),
    ("--map NAME", "starts on this map at once"),
    ("-console", "opens the console at the start"),
    (
        "+COMMAND",
        "runs a console command at the start, for example <code>+connect ADDRESS</code>",
    ),
    ("-fullscreen", "on the whole screen"),
    ("-windowed", "in a window"),
    ("-w WIDTH", "the width of the picture"),
    ("-h HEIGHT", "the height of the picture"),
    ("-freq HERTZ", "the refresh rate of the screen"),
    ("-nosound", "without sound"),
    ("-nomousegrab", "does not hold the mouse in the window"),
    ("-dev", "shows the messages for developers in the console"),
    ("-condebug", "also writes the console into a file"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn the_game_knows_the_start_options() {
        let source = super::super::workspace_root().join("crates/cs-client/src/main.rs");
        let source = super::super::read_text(&source).expect("source");
        for (option, _) in super::START {
            let option = option.split(' ').next().unwrap_or(option);
            assert!(
                option == "+COMMAND" || source.contains(&format!("\"{option}\"")),
                "{option}"
            );
        }
    }
}
