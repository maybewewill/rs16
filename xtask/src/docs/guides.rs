//! The guides: the Markdown files of `docs/`, a page for each chapter.

use std::collections::BTreeMap;
use std::path::Path;

use super::markdown::{self, Head, Links};
use super::page::{self, GITHUB, Page};
use super::reference::{Reference, link, plain};

struct Guide {
    file: &'static str,
    /// The page below `docs/guide/`.
    page: &'static str,
    title: &'static str,
    /// The start of the head at which the page begins; it ends where the next one of the same
    /// file begins. Nothing for the start of the file.
    from: &'static str,
}

const fn guide(
    file: &'static str,
    page: &'static str,
    title: &'static str,
    from: &'static str,
) -> Guide {
    Guide {
        file,
        page,
        title,
        from,
    }
}

const GUIDES: [Guide; 16] = [
    guide("MODDING.md", "plugins", "Plugins of this server", ""),
    guide("MODDING.md", "python", "Plugins in Python", "1. Python"),
    guide("MODDING.md", "rust", "Plugins in Rust", "2. Rust"),
    guide("MODDING.md", "cpp-go", "Plugins in C++ and Go", "3. C++"),
    guide(
        "MODDING.md",
        "game",
        "Hooks, entities and messages",
        "4. Shared",
    ),
    guide(
        "MODDING.md",
        "features",
        "Classes for whole features",
        "Classes for whole features",
    ),
    guide(
        "MODDING.md",
        "players-and-bots",
        "Orders for players and bots",
        "What a player may do",
    ),
    guide(
        "MODDING.md",
        "data",
        "Saved data, time and cvars",
        "What plugins keep",
    ),
    guide(
        "MODDING.md",
        "weapons-and-rounds",
        "Players, weapons and rounds",
        "About a player",
    ),
    guide(
        "MODDING.md",
        "original-client",
        "Players with the original game",
        "5. Players",
    ),
    guide(
        "MODDING.md",
        "amxx-plugins",
        "Running .amxx plugins",
        "6. AMX",
    ),
    guide("MODDING.md", "faults", "When a plugin fails", "7. Crash"),
    guide(
        "MODDING-TOOLS.md",
        "tools",
        "Tests and tools for authors",
        "",
    ),
    guide(
        "MODDING-TOOLS.md",
        "places",
        "Named places of a map",
        "Named places",
    ),
    guide(
        "SHOWPIECES.md",
        "showpieces",
        "Rewind, commander, battle royale",
        "",
    ),
    guide(
        "physics-and-portals.md",
        "physics",
        "Physics, a gravity gun and portals",
        "",
    ),
];

/// Guides for who runs a server.
const SERVER: [Guide; 1] = [guide("DEPLOYMENT.md", "deployment", "Run a server", "")];

pub const SITE: &str = "https://maybewewill.github.io/rs16/";

pub struct Guides {
    pub pages: Vec<Page>,
    /// The heads of each page, for the search.
    pub heads: Vec<(String, Head)>,
}

/// The part of a file that is one page, with the head it begins with left out.
fn chapters(files: &BTreeMap<&str, String>) -> Result<Vec<(&'static Guide, String)>, String> {
    let all: Vec<&'static Guide> = GUIDES.iter().chain(&SERVER).collect();
    let mut chapters = Vec::new();
    for (number, guide) in all.iter().enumerate() {
        let text = &files[guide.file];
        let start = |guide: &Guide| {
            let missing = || format!("{} has no head `{}`", guide.file, guide.from);
            find_head(text, guide.from).ok_or_else(missing)
        };
        let end = match all.get(number + 1).filter(|next| next.file == guide.file) {
            Some(next) => start(next)?,
            None => text.len(),
        };
        chapters.push((*guide, text[start(guide)?..end].to_string()));
    }
    Ok(chapters)
}

/// Where the line of the head that begins with `words` starts. Heads in code are none.
fn find_head(text: &str, words: &str) -> Option<usize> {
    let mut at = 0;
    let mut code = false;
    for line in text.split_inclusive('\n') {
        code ^= line.trim_start().starts_with("```");
        let head = markdown::head(line.trim_end()).filter(|_| !code);
        if head.is_some_and(|h| words.is_empty() || h.1.starts_with(words)) {
            return Some(at);
        }
        at += line.len();
    }
    None
}

/// Makes the first head the title of the page and moves the others below it.
fn from_the_top(chapter: &str, title: &str) -> String {
    let mut out = format!("# {title}\n");
    let mut code = false;
    let mut first = None;
    for line in chapter.lines() {
        code ^= line.trim_start().starts_with("```");
        match markdown::head(line).filter(|_| !code) {
            Some((level, text)) => match first {
                None => first = Some(level),
                Some(top) => {
                    let level = (level + 1).saturating_sub(top).max(2);
                    out += &format!("{} {text}\n", "#".repeat(level));
                }
            },
            None => {
                out += line;
                out.push('\n');
            }
        }
    }
    out
}

struct Here<'a> {
    file: &'static str,
    /// File and head to page and place.
    places: &'a BTreeMap<(String, String), String>,
    reference: &'a Reference,
}

impl Links for Here<'_> {
    fn target(&self, to: &str) -> Option<String> {
        if let Some(page) = to.strip_prefix(SITE) {
            return Some(format!("../../{page}"));
        }
        if to.starts_with("https://") {
            return Some(to.to_string());
        }
        let (file, head) = to.split_once('#').unwrap_or((to, ""));
        let file = if file.is_empty() { self.file } else { file };
        if file == "dev/plugin-core.md" {
            return Some("../amxx.html".into());
        }
        if let Some(place) = self.places.get(&(file.to_string(), head.to_string())) {
            return Some(place.clone());
        }
        Some(match file.strip_prefix("../") {
            Some(file) => format!("{GITHUB}/blob/main/{file}"),
            None => format!("{GITHUB}/blob/main/docs/{file}"),
        })
    }

    fn code(&self, code: &str) -> Option<String> {
        self.reference
            .place(code)
            .map(|place| format!("../{place}"))
    }
}

pub fn read(root: &Path, reference: &Reference) -> Result<Guides, String> {
    let mut files = BTreeMap::new();
    for guide in GUIDES.iter().chain(&SERVER) {
        files.insert(
            guide.file,
            super::read_text(&root.join("docs").join(guide.file))?,
        );
    }
    let chapters = chapters(&files)?;
    let mut places = BTreeMap::new();
    for (guide, text) in &chapters {
        let page = format!("{}.html", guide.page);
        let file = guide.file.to_string();
        places
            .entry((file.clone(), String::new()))
            .or_insert_with(|| page.clone());
        let mut code = false;
        for line in text.lines() {
            code ^= line.trim_start().starts_with("```");
            if let Some((_, head)) = markdown::head(line).filter(|_| !code) {
                let id = markdown::slug(&plain(head));
                let place = format!("{page}#{id}");
                places.entry((file.clone(), id)).or_insert(place);
            }
        }
        // The head of the page itself has another name there.
        if let Some((_, head)) = text.lines().next().and_then(markdown::head) {
            places.insert((file, markdown::slug(&plain(head))), page);
        }
    }
    let mut pages = Vec::new();
    let mut all_heads = Vec::new();
    for (guide, text) in &chapters {
        let here = Here {
            file: guide.file,
            places: &places,
            reference,
        };
        let (main, heads) = markdown::render(&from_the_top(text, guide.title), &here);
        let path = format!("guide/{}.html", guide.page);
        let toc: Vec<_> = heads
            .iter()
            .filter(|h| (2..=3).contains(&h.level))
            .map(|h| (h.id.clone(), h.text.clone(), h.level == 2))
            .collect();
        all_heads.extend(heads.into_iter().map(|h| (path.clone(), h)));
        pages.push(Page {
            path,
            title: guide.title.into(),
            about: first_words(text),
            side: String::new(),
            main,
            toc: if toc.len() > 1 {
                page::toc(&toc)
            } else {
                String::new()
            },
        });
    }
    Ok(Guides {
        pages,
        heads: all_heads,
    })
}

/// The first sentence of a chapter, for search engines.
fn first_words(text: &str) -> String {
    let paragraph = text.lines().find(|line| {
        line.starts_with(|c: char| c.is_alphabetic() || c == '`') && link(line).is_none()
    });
    let text = plain(paragraph.unwrap_or_default()).replace("**", "");
    super::docstring::first_sentence(&text)
        .chars()
        .take(160)
        .collect()
}

/// The guides in the side column; `up` leads to `docs/`.
pub fn side(up: &str, current: &str) -> String {
    let links = |guides: &[Guide]| -> String {
        let link = |g: &Guide| {
            let on = current == format!("guide/{}.html", g.page);
            super::reference::side_link(&format!("{up}guide/{}.html", g.page), g.title, None, on)
        };
        guides.iter().map(link).collect()
    };
    let part = |name: &str, pages: &[(&str, &str)]| -> String {
        let mut out = format!("<h2>{name}</h2>");
        for (path, title) in pages {
            let to = match *path {
                "index.html" if up.is_empty() => "./".to_string(),
                "index.html" => up.to_string(),
                path => format!("{up}{}", path.trim_end_matches("index.html")),
            };
            out += &super::reference::side_link(&to, title, None, current == *path);
        }
        out
    };
    let start = part(
        "Write a plugin",
        &[
            ("index.html", "Your first plugin"),
            ("ai.html", "Let an AI write it"),
        ],
    );
    let reference = part(
        "Reference",
        &[
            ("api/index.html", "All functions"),
            ("events.html", "Events"),
            ("permissions.html", "Permissions"),
            ("amxx.html", "From AMX Mod X"),
            ("cvars.html", "Console"),
            ("tools.html", "Menu, HUD and effect designer"),
        ],
    );
    format!(
        "{start}{reference}<h2>Guides</h2>{}<h2>Servers</h2>{}",
        links(&GUIDES),
        links(&SERVER)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chapter_begins_with_its_title() {
        let chapter = "### 2. Rust\ntext\n```bash\n# no head\n```\n### Next\n#### Below\n";
        assert_eq!(
            from_the_top(chapter, "Plugins in Rust"),
            "# Plugins in Rust\ntext\n```bash\n# no head\n```\n## Next\n## Below\n"
        );
        let chapter = "## 2. Rust\n### Next\n#### Below\n";
        assert_eq!(from_the_top(chapter, "R"), "# R\n## Next\n### Below\n");
    }

    #[test]
    fn heads_in_code_are_not_found() {
        let text = "```\n# a b\n```\n# a c\n";
        assert_eq!(find_head(text, "a"), Some(14));
        assert_eq!(find_head(text, "x"), None);
    }
}
