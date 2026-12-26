//! What `cargo xtask mod new --kind KIND` starts from: a small finished plugin of that kind with
//! its tests. The Python and the Rust one do the same, so the tests are the same, too.

/// The tests that every new plugin has, in `plugin_test.py`.
pub const TESTS: &str = "plugin_test.py";
/// Those of a plugin without a kind.
pub const PLAIN_TEST: &str = include_str!("../templates/hello_test.py");

pub struct Kind {
    pub name: &'static str,
    pub about: &'static str,
    /// What it may do, for `mod.toml`.
    pub permissions: &'static str,
    pub python: &'static str,
    pub rust: &'static str,
    pub test: &'static str,
}

macro_rules! kind {
    ($name:literal, $permissions:literal, $about:literal) => {
        Kind {
            name: $name,
            about: $about,
            permissions: $permissions,
            python: include_str!(concat!("../templates/", $name, ".py")),
            rust: include_str!(concat!("../templates/", $name, ".rs")),
            test: include_str!(concat!("../templates/", $name, "_test.py")),
        }
    };
}

pub const KINDS: [Kind; 5] = [
    kind!(
        "weapon",
        r#""entities", "messages", "vfx""#,
        "a weapon of its own that players buy with a command"
    ),
    kind!(
        "gamemode",
        r#""entities", "messages", "timers", "commands""#,
        "one bullet each, respawns, a score and a winner"
    ),
    kind!(
        "menu",
        r#""entities", "messages", "menus""#,
        "a shop with prices"
    ),
    kind!(
        "entity",
        r#""entities", "messages", "sound", "files", "vfx""#,
        "a medkit that is thrown and heals who walks over it"
    ),
    kind!(
        "command",
        r#""entities", "messages", "admins""#,
        "a command for players and one for admins"
    ),
];

pub fn find(name: &str) -> Result<&'static Kind, String> {
    KINDS.iter().find(|k| k.name == name).ok_or_else(|| {
        let all: Vec<_> = KINDS
            .iter()
            .map(|k| format!("  {:9} {}", k.name, k.about))
            .collect();
        format!(
            "there is no --kind `{name}`. The kinds:\n{}",
            all.join("\n")
        )
    })
}
