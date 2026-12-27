//! The text for an AI that writes plugins: the rules of `docs/api/ai-rules.md` and the whole
//! interface in as few words as possible.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use cs_mod_api::{HookId, HookPhase};

use super::docstring::first_sentence;
use super::entries::{Entry, Sort};
use super::events::{Events, GROUPS};
use super::page::{self, Page};
use super::reference::{Reference, plain};

const HEAD: &str = "\nA name in [brackets] is the permission that a function needs, or a field to \
    set it. Everything after the `*` has to be named.\n";

/// `docs/ai-prompt.txt`
pub fn prompt(root: &Path, reference: &Reference, events: &Events) -> Result<String, String> {
    let rules = super::read_text(&root.join("docs/api/ai-rules.md"))?;
    let mut out = rules.trim_end().to_string();
    out.push('\n');
    out.push_str(HEAD);
    out.push('\n');
    // `_F` is only for the types of the stub itself.
    let aliases = reference.aliases.iter();
    for (name, value) in aliases.filter(|a| !a.0.starts_with('_')) {
        let _ = writeln!(out, "{name} = {}", super::entries::readable(value));
    }
    for part in parts(reference) {
        class(&mut out, &part);
    }
    hooks(&mut out, reference, events);
    Ok(out)
}

/// The entries of each class that a script knows, in the order of the stub.
fn parts(reference: &Reference) -> Vec<Vec<&Entry>> {
    let mut order: Vec<&str> = Vec::new();
    let mut parts: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in &reference.entries {
        let class = entry.key.split('.').next().unwrap_or(&entry.key);
        // The hooks have a list of their own, with the fields of the event.
        if matches!(class, "HookId" | "HookPhase") {
            continue;
        }
        if !order.contains(&class) {
            order.push(class);
        }
        parts.entry(class).or_default().push(entry);
    }
    order
        .iter()
        .map(|class| parts.remove(class).unwrap_or_default())
        .collect()
}

/// Classes that are used in ways that a signature and one sentence do not tell.
const IN_FULL: [&str; 11] = [
    "GameMode",
    "Hud",
    "Leaderboard",
    "Menu",
    "PlayerClass",
    "PlayerData",
    "Scheduler",
    "Shop",
    "Storage",
    "Test",
    "Zone",
];

fn class(out: &mut String, entries: &[&Entry]) {
    let Some(first) = entries.first() else {
        return;
    };
    let head = entries.iter().find(|e| e.sort == Sort::Class);
    let name = first.key.split('.').next().unwrap_or(&first.key);
    let _ = write!(out, "\n## {name}\n");
    if let Some(head) = head {
        for line in &head.python {
            let _ = writeln!(out, "{}", one_line(line));
        }
        let _ = writeln!(out, "{}", words(head));
    }
    let in_full = IN_FULL.contains(&name);
    let mut told = BTreeSet::new();
    if let Some(head) = head.filter(|_| in_full) {
        details(out, head, &mut told);
    }
    let constants: Vec<String> = entries
        .iter()
        .filter(|e| e.sort == Sort::Constant)
        .map(|e| {
            let value = e.value.as_deref().unwrap_or_default();
            let name = e.key.split_once('.').map_or(e.key.as_str(), |k| k.1);
            let notes = e.doc.notes.join(" ");
            if notes.is_empty() {
                format!("{name}={value}")
            } else {
                format!("{name}={value} ({})", plain(&notes).trim_end_matches('.'))
            }
        })
        .collect();
    if !constants.is_empty() {
        let _ = writeln!(out, "{}", constants.join(", "));
    }
    for entry in entries {
        if matches!(entry.sort, Sort::Class | Sort::Constant) {
            continue;
        }
        for (number, line) in entry.python.iter().enumerate() {
            let line = one_line(line);
            if number + 1 < entry.python.len() {
                let _ = writeln!(out, "{line}");
                continue;
            }
            let permission = entry.permission.as_ref();
            let permission = permission.map_or(String::new(), |p| format!(" [{p}]"));
            let _ = writeln!(out, "{line}{permission}: {}", words(entry));
        }
        if in_full {
            details(out, entry, &mut told);
        } else if entry.python.iter().any(|line| line.contains("dict[")) {
            line(out, &format!("Returns: {}", entry.doc.returns));
        }
    }
}

/// What the parameters mean, what comes back and the notes. What many functions of a class have in
/// common stands there once.
fn details(out: &mut String, entry: &Entry, told: &mut BTreeSet<String>) {
    for (name, words) in &entry.doc.args {
        let words = format!("{name}: {words}");
        if told.insert(words.clone()) {
            line(out, &words);
        }
    }
    if !entry.doc.returns.is_empty() {
        line(out, &format!("Returns: {}", entry.doc.returns));
    }
    for note in &entry.doc.notes {
        if told.insert(note.clone()) {
            line(out, note);
        }
    }
}

fn line(out: &mut String, words: &str) {
    let _ = writeln!(out, "  {}", plain(words).trim_end_matches('.'));
}

/// The first sentence of an entry, without the marks that a reader on the web needs.
fn words(entry: &Entry) -> String {
    plain(entry.doc.first_sentence())
        .trim_end_matches('.')
        .to_string()
}

/// A signature that stands on several lines, on one.
pub fn one_line(signature: &str) -> String {
    let mut out = String::new();
    for line in signature.lines() {
        let line = line.trim();
        if !out.is_empty() && !out.ends_with('(') && !line.starts_with(')') {
            out.push(' ');
        }
        if line.starts_with(')') && out.ends_with(',') {
            out.pop();
        }
        out.push_str(line);
    }
    out
}

fn hooks(out: &mut String, reference: &Reference, events: &Events) {
    out.push_str(
        "\n## The hooks and the fields of their event\nFields with a ! can be changed in `pre`. \
         What a field holds is told under Event.\n",
    );
    for name in GROUPS.iter().flat_map(|g| g.1) {
        let Some(entry) = reference.of(&format!("HookId.{}", name.to_ascii_uppercase())) else {
            continue;
        };
        let hook = HookId::ALL.iter().find(|h| h.as_name() == *name);
        let phases: Vec<&str> = [(HookPhase::Pre, "pre"), (HookPhase::Post, "post")]
            .into_iter()
            .filter(|(phase, _)| hook.is_some_and(|h| h.is_called(*phase)))
            .map(|(_, name)| name)
            .collect();
        let fields = events.fields(name, reference);
        let fields: Vec<String> = fields
            .iter()
            .map(|f| format!("{}{}", f.name, if f.change { "!" } else { "" }))
            .collect();
        let _ = writeln!(
            out,
            "{name} ({}): {}. Fields: {}",
            phases.join(", "),
            words(entry),
            if fields.is_empty() {
                "none".to_string()
            } else {
                fields.join(", ")
            }
        );
    }
}

/// `docs/ai.html`
pub fn page(prompt: &str) -> Page {
    let main = format!(
        r#"<h1>Let an AI write it</h1>
<p>You do not have to write code. Give this text to an AI like Claude, ChatGPT or Gemini, say what the plugin should do, and it answers with a plugin that fits this server.</p>
<ol>
<li>Copy the prompt. It has the rules, three working plugins and every function, {size} thousand characters.</li>
<li>Paste it into a new chat, and write at the end what you want. For example: <em>What I want: who kills with the knife gets $1000 and a green message in the chat.</em></li>
<li>Save the answer as <code>my_plugin.py</code> and test it: <code>cs-server --test-plugin my_plugin.py</code>. If a test fails, give the AI what the server wrote.</li>
<li>Put the file into a folder and play: <code>cs-server --map de_dust2 --mods-dir my_plugins</code></li>
</ol>
<p><button type="button" class="btn main" data-copy="prompt">Copy the prompt</button> <a class="btn" href="ai-prompt.txt">Open it as text</a></p>
<p class="note">An AI can be wrong. Read a plugin before you give it to a server with players, above all the list of its <a href="permissions.html">permissions</a>.</p>
<pre class="code prompt" id="prompt" data-from="ai-prompt.txt">The prompt is in ai-prompt.txt.</pre>
<h2 id="agents">For an AI that reads web pages itself</h2>
<p>Give it one of these addresses. <a href="../llms-full.txt"><code>llms-full.txt</code></a> is the prompt above, <a href="../llms.txt"><code>llms.txt</code></a> a short list of what is on this website.</p>
<h2 id="old">An AMX Mod X plugin as the start</h2>
<p>Paste the <code>.sma</code> file under the prompt and write: <em>What I want: the same as this AMX Mod X plugin.</em> The page <a href="amxx.html">From AMX Mod X</a> tells which of its functions exist here.</p>
"#,
        size = prompt.len().div_ceil(1000),
    );
    Page {
        path: "ai.html".into(),
        title: "Let an AI write your plugin".into(),
        about: "A prompt for Claude, ChatGPT or Gemini with the rules and all functions of \
                ReStrike, so that an AI writes plugins that work."
            .into(),
        side: String::new(),
        main,
        toc: page::toc(&[
            (
                "agents".into(),
                "For an AI that reads web pages".into(),
                true,
            ),
            (
                "old".into(),
                "An AMX Mod X plugin as the start".into(),
                true,
            ),
        ]),
    }
}

/// `llms.txt`: what is where, for an AI that looks for it.
pub fn list(reference: &Reference) -> String {
    let site = super::guides::SITE;
    let mut out = format!(
        "# ReStrike\n\n> A Counter-Strike 1.6 client and server written in Rust. Servers are \
         extended with plugins in Python, Rust, C++ and Go, and run compiled AMX Mod X plugins.\n\n\
         To write a plugin read llms-full.txt first: the rules, three examples and every function.\n\n\
         ## Plugins\n\n\
         - [Everything in one text]({site}llms-full.txt)\n\
         - [Your first plugin]({site}docs/)\n\
         - [Events]({site}docs/events.html): all hooks with their fields\n\
         - [Permissions]({site}docs/permissions.html)\n\
         - [From AMX Mod X]({site}docs/amxx.html): every native and what to use here\n\
         - [Console]({site}docs/cvars.html): variables and commands\n\
         - [Plugins to download]({site}mods/)\n\n## Functions\n\n"
    );
    for topic in &reference.topics {
        let intro = plain(&topic.intro);
        let _ = writeln!(
            out,
            "- [{}]({site}docs/api/{}.html): {}",
            topic.title,
            topic.id,
            first_sentence(&intro)
        );
    }
    let _ = write!(
        out,
        "\n## Servers\n\n- [Run a server]({site}docs/guide/deployment.html)\n- [Source code]({})\n",
        page::GITHUB
    );
    out
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn a_long_signature_is_put_on_one_line() {
        assert_eq!(
            one_line("a.b(\n    x: int,\n    *,\n    y: int = 0,\n) -> None"),
            "a.b(x: int, *, y: int = 0) -> None"
        );
        assert_eq!(one_line("a.b(x: int)"), "a.b(x: int)");
    }
}
