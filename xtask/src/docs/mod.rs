//! The documentation of the website, made from the source: `cargo xtask docs-build`.

mod ai;
mod amxx;
mod calls;
mod cvars;
mod docstring;
mod entries;
mod events;
mod guides;
mod markdown;
pub(crate) mod page;
mod permissions;
mod reference;
mod sdk;
mod search;
mod start;
mod stub;
mod topics;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use page::Page;

/// The text of a file with plain line ends, whatever git made of them.
pub(crate) fn read_text(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.replace("\r\n", "\n"))
}

/// The files of a folder with this ending, by name.
fn files_in(folder: &Path, ending: &str) -> Result<Vec<PathBuf>, String> {
    let wrong = |e: std::io::Error| format!("{}: {e}", folder.display());
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(wrong)? {
        let path = entry.map_err(wrong)?.path();
        if path.extension().is_some_and(|e| e == ending) {
            all.push(path);
        }
    }
    all.sort();
    Ok(all)
}

/// What was written.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DocsPortalStats {
    pub pages: usize,
    pub functions: usize,
    pub hooks: usize,
    pub cvars: usize,
    pub amxx_names: usize,
    pub search_entries: usize,
}

/// Addresses that were on the web before, and where their content is now.
pub const MOVED: [(&str, &str, &str); 9] = [
    ("api.html", "api/", "All functions for plugins"),
    ("hooks.html", "events.html", "Events"),
    ("amxx-migration.html", "amxx.html", "From AMX Mod X"),
    ("cvars-deployment.html", "cvars.html", "Console"),
    (
        "vfx-menus.html",
        "tools.html",
        "Menu, HUD and effect designer",
    ),
    ("console-binds.html", "cvars.html", "Console"),
    ("modern-graphics.html", "cvars.html", "Console"),
    ("parity-architecture.html", "./", "Docs"),
    ("web-pwa.html", "guide/deployment.html", "Run a server"),
];

/// Writes the documentation below `out/docs`, and the texts for an AI beside it.
pub fn generate_docs_portal_with_root(root: &Path, out: &Path) -> Result<DocsPortalStats, String> {
    let reference = reference::Reference::read(root)?;
    let events = events::Events::read(root)?;
    let guides = guides::read(root, &reference)?;
    let names = amxx::read(root, &reference)?;
    let console = cvars::read(root)?;
    let prompt = ai::prompt(root, &reference, &events)?;

    let mut pages = vec![start::page(&reference)];
    pages.extend(reference.pages());
    pages.push(events.page(&reference));
    pages.push(permissions::page(&reference));
    pages.push(amxx::page(&names, &reference));
    pages.push(cvars::page(&console));
    pages.push(ai::page(&prompt));
    pages.push(Page {
        path: "tools.html".into(),
        title: "Menu, HUD and effect designer".into(),
        about: "Set up a menu, a text on the screen or an effect for Counter-Strike 1.6, see a \
                sketch of it and copy the plugin."
            .into(),
        main: include_str!("designer.html").into(),
        ..Page::default()
    });
    pages.extend(guides.pages.iter().cloned());
    for page in &mut pages {
        if page.side.is_empty() {
            page.side = guides::side(&page::up(&page.path), &page.path);
        }
    }

    let docs = out.join("docs");
    for page in &pages {
        write(&docs.join(&page.path), &page.html())?;
    }
    for (old, new, title) in MOVED {
        write(&docs.join(old), &page::moved(new, title))?;
    }
    write(&docs.join("docs.js"), include_str!("docs.js"))?;
    write(&docs.join("designer.js"), include_str!("designer.js"))?;
    let found = search::list(&reference, &pages, &guides, &names, &console);
    let list = serde_json::to_string(&found).map_err(|e| format!("search.json: {e}"))?;
    write(&docs.join("search.json"), &list)?;
    write(&docs.join("ai-prompt.txt"), &prompt)?;
    write(&out.join("llms-full.txt"), &prompt)?;
    write(&out.join("llms.txt"), &ai::list(&reference))?;

    let functions = reference.entries.iter();
    Ok(DocsPortalStats {
        pages: pages.len(),
        functions: functions
            .filter(|e| e.sort == entries::Sort::Function)
            .count(),
        hooks: events.hooks.len(),
        cvars: console.len(),
        amxx_names: names.len(),
        search_entries: found.len(),
    })
}

/// The same for this repository.
pub fn generate_docs_portal(out: &Path) -> Result<DocsPortalStats, String> {
    generate_docs_portal_with_root(&workspace_root(), out)
}

/// The repository: the current folder if it is one, else the one this program was built in.
pub(crate) fn workspace_root() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    if here.join("docs/api/topics.toml").is_file() && here.join("sdk/python").is_dir() {
        return here;
    }
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    built.parent().unwrap_or(built).to_path_buf()
}

/// What the pages of the docs and the plugins need beside them: the style sheet and two icons.
/// `web-build` copies them with everything else.
pub fn copy_look(web: &Path, out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out.join("icons")).map_err(|e| format!("{}: {e}", out.display()))?;
    for file in ["site.css", "icons/icon-192.png", "icons/favicon-32.png"] {
        let from = web.join(file);
        std::fs::copy(&from, out.join(file)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}
