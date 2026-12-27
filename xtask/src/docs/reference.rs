//! The function reference: a page for each topic, and one with all of them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::docstring::Doc;
use super::entries::{self, Entry, Sort};
use super::page::{self, Page, code, code_block, escape};
use super::sdk::Kit;
use super::stub::Stub;
use super::topics::{self, Topic};

pub struct Reference {
    pub entries: Vec<Entry>,
    pub topics: Vec<Topic>,
    /// Where a name is described, below `docs/`: `zone.add` to `api/zones.html#zone-add`.
    pub places: BTreeMap<String, String>,
    /// `Vec3`, `Rgba` and what they are.
    pub aliases: Vec<(String, String)>,
}

impl Reference {
    pub fn read(root: &Path) -> Result<Self, String> {
        let text = super::read_text(&root.join("sdk/python/cs16.pyi"))?;
        let stub = Stub::parse(&text)?;
        let entries = entries::read(root, &stub)?;
        let topics = topics::read(root, &entries)?;
        let mut places = BTreeMap::new();
        for topic in &topics {
            for entry in topic.entries.iter().map(|i| &entries[*i]) {
                let place = format!("api/{}.html#{}", topic.id, entry.id);
                places.insert(entry.title.clone(), place.clone());
                places.insert(entry.key.clone(), place);
            }
        }
        for entry in entries.iter().filter(|e| topics::is_hook(e)) {
            let hook = hook_name(entry);
            let place = format!("events.html#{hook}");
            places.insert(entry.key.clone(), place.clone());
            places.insert(hook, place);
        }
        Ok(Self {
            entries,
            topics,
            places,
            aliases: stub.aliases,
        })
    }

    pub fn of(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// A line of text with `code` and [links](page.html). Code that names something of this
    /// reference leads there; `own` is the entry that the text is about, `up` the way to `docs/`.
    pub fn line(&self, text: &str, up: &str, own: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['`', '[']) {
            out.push_str(&escape(&rest[..at]));
            rest = &rest[at..];
            if let Some((inside, after)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')) {
                let shown = format!("<code>{}</code>", escape(inside));
                match self
                    .place(inside)
                    .filter(|to| !to.ends_with(&format!("#{own}")))
                {
                    Some(to) => _ = write!(out, "<a href=\"{up}{to}\">{shown}</a>"),
                    None => out.push_str(&shown),
                }
                rest = after;
            } else if let Some((words, to, after)) = link(rest) {
                let _ = write!(out, "<a href=\"{}\">{}</a>", escape(to), escape(words));
                rest = after;
            } else {
                out.push_str(&rest[..1]);
                rest = &rest[1..];
            }
        }
        out.push_str(&escape(rest));
        out
    }

    /// `mod.players()` and `@mod.hook(...)` are `mod.players` and `mod.hook`.
    pub fn place(&self, code: &str) -> Option<&String> {
        let name = code.trim_start_matches('@');
        let name = match name.split_once('(') {
            Some((name, rest)) if rest.ends_with(')') => name,
            _ => name,
        };
        self.places.get(name)
    }

    /// The side column of the reference; `up` leads to `docs/`.
    pub fn side(&self, current: &str) -> String {
        let mut out = String::new();
        let mut group = "";
        let _ = write!(
            out,
            "<h2>Reference</h2>{}{}{}",
            side_link("./", "All functions", None, current.is_empty()),
            side_link("../events.html", "Events", None, false),
            side_link("../amxx.html", "From AMX Mod X", None, false),
        );
        for topic in &self.topics {
            if topic.group != group {
                group = &topic.group;
                let _ = write!(out, "<h2>{}</h2>", escape(group));
            }
            let to = format!("{}.html", topic.id);
            let count = Some(topic.entries.len());
            out.push_str(&side_link(&to, &topic.title, count, topic.id == current));
        }
        out
    }

    pub fn pages(&self) -> Vec<Page> {
        let mut pages = vec![self.all()];
        pages.extend(self.topics.iter().map(|topic| self.topic(topic)));
        pages
    }

    /// `docs/api/index.html`: every name with its first sentence.
    fn all(&self) -> Page {
        let functions = self.entries.iter().filter(|e| e.sort == Sort::Function);
        let mut main = format!(
            "<h1>Functions</h1>\n<p>Everything a plugin can use, by topic: {} functions, and the \
             classes and fields that go with them. The names are those of Python. Each entry also \
             shows how Rust, C++ and Go write it.</p>\n",
            functions.count()
        );
        let mut heads = Vec::new();
        let mut group = "";
        for topic in &self.topics {
            if topic.group != group {
                group = &topic.group;
                // A topic may have the name of its group.
                let id = format!("about-{}", page_id(group));
                let _ = writeln!(main, "<h2 id=\"{id}\">{}</h2>", escape(group));
                heads.push((id, group.to_string(), true));
            }
            let id = &topic.id;
            heads.push((id.clone(), topic.title.clone(), false));
            let _ = write!(
                main,
                "<h3 id=\"{id}\"><a href=\"{id}.html\">{}</a></h3>\n<p>{}</p>\n",
                escape(&topic.title),
                self.line(&topic.intro, "../", ""),
            );
            main.push_str(&self.names(topic, &format!("{id}.html")));
        }
        Page {
            path: "api/index.html".into(),
            title: "All functions for plugins".into(),
            about: "All functions, classes and fields for ReStrike plugins, by topic, in Python, \
                    Rust, C++ and Go."
                .into(),
            side: self.side(""),
            main,
            toc: page::toc(&heads),
        }
    }

    /// The table of a topic: each name with its first sentence.
    fn names(&self, topic: &Topic, page: &str) -> String {
        let mut out = String::from(
            "<table><thead><tr><th>Name</th><th>What it does</th></tr></thead><tbody>\n",
        );
        for entry in topic.entries.iter().map(|i| &self.entries[*i]) {
            // Fields and constants of a class stand in the class.
            if in_table(entry, self) {
                continue;
            }
            let _ = writeln!(
                out,
                "<tr><td><a href=\"{page}#{}\"><code>{}</code></a></td><td>{}</td></tr>",
                entry.id,
                escape(&entry.title),
                self.line(entry.doc.first_sentence(), "../", &entry.id),
            );
        }
        out.push_str("</tbody></table>\n");
        out
    }

    fn topic(&self, topic: &Topic) -> Page {
        let mut main = format!(
            "<h1>{}</h1>\n<p>{}</p>\n",
            escape(&topic.title),
            self.line(&topic.intro, "../", "")
        );
        main.push_str(LANGS);
        main.push_str(&self.names(topic, ""));
        let entries: Vec<&Entry> = topic.entries.iter().map(|i| &self.entries[*i]).collect();
        let mut heads = Vec::new();
        let mut at = 0;
        while let Some(entry) = entries.get(at) {
            at += 1;
            let class = entry.sort == Sort::Class;
            heads.push((entry.id.clone(), entry.title.clone(), class));
            main.push_str(&self.entry(entry));
            // The fields and constants of a class are one table below it.
            let rows = entries[at..].iter().take_while(|e| in_table(e, self));
            let rows: Vec<&Entry> = rows.copied().collect();
            at += rows.len();
            if !rows.is_empty() {
                main.push_str(&self.table(&rows));
            }
            main.push_str("</section>\n");
        }
        Page {
            path: format!("api/{}.html", topic.id),
            title: format!("{}: functions for plugins", topic.title),
            about: plain(&topic.intro),
            side: self.side(&topic.id),
            main,
            toc: page::toc(&heads),
        }
    }

    /// The section of an entry, still open.
    fn entry(&self, entry: &Entry) -> String {
        let id = &entry.id;
        let title = escape(&entry.title);
        let mut out =
            format!("<section class=\"fn\" id=\"{id}\"><h3><a href=\"#{id}\">{title}</a></h3>\n");
        if !entry.python.is_empty() {
            let python = entry.python.join("\n");
            let _ = writeln!(
                out,
                "<pre class=\"sig\" data-lang=\"py\">{}</pre>",
                code("python", &python)
            );
            for kit in Kit::ALL {
                out.push_str(&other_language(entry, kit));
            }
        }
        out.push_str(&self.words(&entry.doc, entry));
        out
    }

    /// Everything below the signature.
    fn words(&self, doc: &Doc, entry: &Entry) -> String {
        let up = "../";
        let mut out = String::new();
        for text in &doc.text {
            let _ = writeln!(out, "<p>{}</p>", self.line(text, up, &entry.id));
        }
        if !entry.params.is_empty() {
            out.push_str("<dl class=\"args\">");
            for (name, ty, _) in &entry.params {
                let text = doc.args.iter().find(|a| a.0 == *name).map_or("", |a| &a.1);
                let _ = write!(
                    out,
                    "<dt><code>{name}</code> <span class=\"type\">{}</span></dt><dd>{}</dd>",
                    escape(ty),
                    self.line(text, up, &entry.id)
                );
            }
            out.push_str("</dl>\n");
        }
        if !doc.returns.is_empty() {
            let _ = writeln!(
                out,
                "<p class=\"ret\">{}</p>",
                self.line(&doc.returns, up, &entry.id)
            );
        }
        if let Some(permission) = &entry.permission {
            let links = permission.split(" or ").map(|name| {
                let name = escape(name);
                format!("<a href=\"{up}permissions.html#{name}\"><code>{name}</code></a>")
            });
            let links: Vec<_> = links.collect();
            let when = if entry.only_to_write {
                ", only to set it"
            } else {
                ""
            };
            let _ = writeln!(out, "<p class=\"perm\">{}{when}</p>", links.join(" or "));
        }
        let mut notes: Vec<String> = Vec::new();
        if entry.at_load {
            notes.push("Can also be called while the plugin is loaded.".into());
        }
        // The line of the permission says it already.
        let said =
            |note: &str| entry.only_to_write && note == "Only setting it needs the permission.";
        let told = doc.notes.iter().filter(|note| !said(note));
        notes.extend(told.map(|note| self.line(note, up, &entry.id)));
        if !notes.is_empty() {
            let _ = writeln!(
                out,
                "<div class=\"note\"><p>{}</p></div>",
                notes.join("</p><p>")
            );
        }
        if !doc.example.is_empty() {
            out.push_str(&code_block("py", &doc.example));
        }
        if !doc.amxx.is_empty() {
            let _ = writeln!(
                out,
                "<p class=\"amxx\">AMX Mod X: {}</p>",
                amxx_names(&doc.amxx)
            );
        }
        out
    }

    /// Fields or constants of a class.
    fn table(&self, rows: &[&Entry]) -> String {
        let constants = rows[0].sort == Sort::Constant;
        let head = if constants { "Value" } else { "Type" };
        let mut out = format!(
            "<table><thead><tr><th>Name</th><th>{head}</th><th>What it is</th></tr></thead><tbody>\n"
        );
        // Fields that are read together often have the same example: the first one shows it.
        let mut shown: Vec<&str> = Vec::new();
        for entry in rows {
            let second = entry.value.as_ref().filter(|_| constants);
            let mut words: Vec<String> = Vec::new();
            let mut example = String::new();
            for text in entry.doc.text.iter().chain(&entry.doc.notes) {
                words.push(self.line(text, "../", &entry.id));
            }
            if !entry.doc.example.is_empty() && !shown.contains(&entry.doc.example.as_str()) {
                shown.push(&entry.doc.example);
                // Its lines go on in the next one, or they would make the table wider than the page.
                let block = code_block("py", &entry.doc.example);
                let wrapped = "class=\"code\" style=\"white-space:pre-wrap\"";
                example = block.replacen("class=\"code\"", wrapped, 1);
            }
            if !entry.doc.amxx.is_empty() {
                words.push(format!("AMX Mod X: {}", amxx_names(&entry.doc.amxx)));
            }
            let _ = writeln!(
                out,
                "<tr id=\"{}\"><td><code>{}</code></td><td class=\"type\">{}</td><td>{}{example}</td></tr>",
                entry.id,
                escape(entry.key.split_once('.').map_or(&entry.key, |k| k.1)),
                escape(second.unwrap_or(&entry.ty)),
                words.join("<br>"),
            );
        }
        out.push_str("</tbody></table>\n");
        out
    }
}

/// The buttons that choose the language of the signatures.
const LANGS: &str = "<div class=\"langs\" role=\"group\" aria-label=\"Language of the signatures\">\
<button type=\"button\" data-lang=\"py\" aria-pressed=\"true\">Python</button>\
<button type=\"button\" data-lang=\"rust\" aria-pressed=\"false\">Rust</button>\
<button type=\"button\" data-lang=\"cpp\" aria-pressed=\"false\">C++</button>\
<button type=\"button\" data-lang=\"go\" aria-pressed=\"false\">Go</button></div>\n";

/// Fields of a class that only holds values, and constants, are rows of a table.
fn in_table(entry: &Entry, reference: &Reference) -> bool {
    match entry.sort {
        Sort::Constant => true,
        Sort::Field => {
            let class = |e: &&Entry| e.part == entry.part && e.sort != Sort::Class;
            let mut members = reference.entries.iter().filter(class);
            members.all(|e| e.sort == Sort::Field)
        }
        _ => false,
    }
}

/// The same function in another language, hidden until a reader chooses it.
fn other_language(entry: &Entry, kit: Kit) -> String {
    let key = kit.key();
    match entry.kits.get(&kit) {
        Some(lines) if !lines.is_empty() => format!(
            "<pre class=\"sig\" data-lang=\"{key}\" hidden>{}</pre>\n",
            code(key, &lines.join("\n"))
        ),
        _ if entry.sort == Sort::Class => format!(
            "<p class=\"note\" data-lang=\"{key}\" hidden>This is how Python makes it. <a \
             href=\"../guide/features.html\">The guide</a> shows the same in {}.</p>\n",
            kit.name()
        ),
        _ => format!(
            "<p class=\"note\" data-lang=\"{key}\" hidden>{} has no function of its own for this.</p>\n",
            kit.name()
        ),
    }
}

fn amxx_names(names: &[String]) -> String {
    let names: Vec<_> = names
        .iter()
        .map(|n| format!("<code>{}</code>", escape(n)))
        .collect();
    names.join(", ")
}

/// `[words](page.html)` at the start of `text`, and what comes after it.
pub fn link(text: &str) -> Option<(&str, &str, &str)> {
    let (words, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (to, after) = rest.split_once(')')?;
    let plain = !words.contains(['[', ']', '\n']) && !to.contains([' ', '(', '\n']);
    plain.then_some((words, to, after))
}

/// A text without its marks.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((words, _, after)) = link(rest) {
            out.push_str(words);
            rest = after;
        } else {
            out.push('[');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out.replace('`', "")
}

pub fn side_link(to: &str, name: &str, count: Option<usize>, on: bool) -> String {
    let on = if on { " aria-current=\"page\"" } else { "" };
    let count = count.map_or(String::new(), |n| format!("<small>{n}</small>"));
    format!("<a href=\"{to}\"{on}>{}{count}</a>", escape(name))
}

/// `Whole features` is `whole-features`.
pub fn page_id(text: &str) -> String {
    let letters = text.chars().map(|c| if c == ' ' { '-' } else { c });
    letters.map(|c| c.to_ascii_lowercase()).collect()
}

/// `HookId.PLAYER_SPAWN` is `player_spawn`.
pub fn hook_name(entry: &Entry) -> String {
    entry.key["HookId.".len()..].to_ascii_lowercase()
}
