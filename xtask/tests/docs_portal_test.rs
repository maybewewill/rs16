//! The generated website: the documentation below `docs/` and the plugins below `mods/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use cs_mod_api::{HookId, HookPhase};
use cs_mod_py::PySourceSyntaxCheck;
use xtask::docs::{self, DocsPortalStats};
use xtask::mods_hub_gen::{self, ModsHubStats};
use xtask::parity;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits directly inside workspace root")
        .to_path_buf()
}

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "cs16_docs_portal_{label}_{}_{}",
        std::process::id(),
        nanos
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn collect_expected_mod_ids(root: &Path) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for sub in ["std", "community", "gamemodes"] {
        let dir = root.join("mods").join(sub);
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir).expect("read mods subdir").flatten() {
            let path = entry.path();
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // `NAME_test.py` holds the tests of `NAME.py`.
            if fname.ends_with("_test.py") {
                continue;
            }
            if path.is_file() && fname.ends_with(".py") {
                let src = fs::read_to_string(&path).expect("read py plugin");
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("p");
                let id = cs_mod_py::PySourceSyntaxCheck::check(fname, &src)
                    .ok()
                    .and_then(|r| r.meta.id)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| stem.to_string());
                ids.insert(id);
            } else if path.is_dir() && path.join("mod.toml").is_file() {
                let raw = fs::read_to_string(path.join("mod.toml")).expect("read mod.toml");
                let m = cs_mod_api::ModManifest::parse_toml(&raw).expect("valid mod.toml");
                ids.insert(m.id);
            }
        }
    }
    ids
}

fn extract_attr_values(html: &str, attr: &str) -> Vec<String> {
    let needle = format!("{attr}=\"");
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        if let Some(end) = after.find('"') {
            out.push(after[..end].to_string());
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    out
}

/// The whole site as `docs-build` writes it, made once for all tests of this file.
struct Site {
    out: PathBuf,
    docs: DocsPortalStats,
    mods: ModsHubStats,
    /// Every page: its path below `out` with `/` and its text.
    pages: BTreeMap<String, String>,
}

impl Site {
    fn text(&self, name: &str) -> String {
        let path = self.out.join(name);
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn json(&self, name: &str) -> serde_json::Value {
        serde_json::from_str(&self.text(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The names in the search list and the pages they lead to.
    fn search(&self) -> BTreeMap<String, Vec<String>> {
        let list = self.json("docs/search.json");
        let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in list.as_array().expect("a list") {
            let part = |i: usize| entry[i].as_str().expect("three texts").to_string();
            assert!(!part(0).is_empty() && !part(1).is_empty(), "{entry}");
            all.entry(part(0)).or_default().push(part(2));
        }
        all
    }
}

fn site() -> &'static Site {
    static SITE: OnceLock<Site> = OnceLock::new();
    SITE.get_or_init(|| {
        let root = workspace_root();
        // In the build folder, always the same one: nothing is left behind by each run.
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("docs_site");
        let _ = fs::remove_dir_all(&out);
        docs::copy_look(&root.join("web"), &out).expect("the style sheet and the icons");
        let docs = docs::generate_docs_portal_with_root(&root, &out).expect("the docs");
        let mods = mods_hub_gen::generate_mods_hub_with_root(&root, &out).expect("the plugins");
        let mut pages = BTreeMap::new();
        for folder in ["docs", "docs/api", "docs/guide", "mods"] {
            for file in fs::read_dir(out.join(folder)).expect("a folder").flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if name.ends_with(".html") {
                    let html = fs::read_to_string(file.path()).expect("a page");
                    pages.insert(format!("{folder}/{name}"), html);
                }
            }
        }
        Site {
            out,
            docs,
            mods,
            pages,
        }
    })
}

/// The code of all `<pre>` with a class of code: its language and what is inside.
fn code_blocks(html: &str) -> Vec<(String, &str)> {
    let mut out = Vec::new();
    for part in html.split("<pre class=\"").skip(1) {
        let (tag, rest) = part.split_once('>').expect("the end of the tag");
        let inside = rest.split_once("</pre>").expect("the end of the code").0;
        let lang = tag
            .split_once("data-lang=\"")
            .map_or("", |(_, l)| l.split('"').next().unwrap());
        out.push((lang.to_string(), inside));
    }
    out
}

/// Inside code there is nothing but text and the marks of the style sheet, one in another never.
fn assert_clean_code(page: &str, inside: &str) {
    let mut open = false;
    let mut rest = inside;
    while let Some(at) = rest.find(['<', '>']) {
        let tail = &rest[at..];
        let mark = ["k", "s", "c", "n", "d"].iter().find_map(|class| {
            let tag = format!("<span class=\"{class}\">");
            tail.starts_with(&tag).then_some(tag.len())
        });
        let shown = || inside.chars().take(200).collect::<String>();
        rest = match mark {
            Some(len) => {
                assert!(!open, "{page}: a mark in a mark: {}", shown());
                open = true;
                &tail[len..]
            }
            None => {
                let after = tail.strip_prefix("</span>");
                let after =
                    after.unwrap_or_else(|| panic!("{page}: a raw `<` or `>`: {}", shown()));
                assert!(open, "{page}: `</span>` without a mark: {}", shown());
                open = false;
                after
            }
        };
    }
    assert!(!open, "{page}: a mark stays open: {inside}");
}

/// Every tag is closed, in the right order.
fn assert_closed_tags(page: &str, html: &str) {
    const ALONE: [&str; 9] = [
        "meta", "link", "img", "input", "br", "hr", "source", "wbr", "!doctype",
    ];
    let mut open: Vec<&str> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let end = rest
            .find('>')
            .unwrap_or_else(|| panic!("{page}: a tag without its end"));
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        let name = tag
            .trim_start_matches('/')
            .split([' ', '\n'])
            .next()
            .unwrap_or("");
        if tag.starts_with('/') {
            assert_eq!(
                open.pop(),
                Some(name),
                "{page}: </{name}> closes something else"
            );
        } else if !ALONE.contains(&name) {
            open.push(name);
            // What is inside is no HTML.
            if name == "script" {
                rest = &rest[rest.find("</script>").expect("the end of the script")..];
            }
        }
    }
    assert!(open.is_empty(), "{page}: not closed: {open:?}");
}

#[test]
fn the_numbers_are_those_of_the_sources() {
    let site = site();
    let called = |h: &&HookId| {
        [HookPhase::Pre, HookPhase::Post]
            .iter()
            .any(|p| h.is_called(*p))
    };
    let hooks: Vec<_> = HookId::ALL.iter().filter(called).collect();
    assert_eq!(hooks.len(), 78);
    assert_eq!(site.docs.hooks, hooks.len());
    assert!(site.docs.functions >= 380, "{:?}", site.docs);
    assert!(site.docs.amxx_names > 1400, "{:?}", site.docs);
    let moved = docs::MOVED.len();
    let real = site.pages.keys().filter(|p| p.starts_with("docs/")).count() - moved;
    assert_eq!(site.docs.pages, real);

    let search = site.search();
    for hook in hooks {
        let name = hook.as_name();
        let place = format!("events.html#{name}");
        assert!(
            search[name].contains(&place),
            "{name} is not in the search list"
        );
    }
}

#[test]
fn every_console_variable_is_in_the_table_and_in_the_search() {
    let site = site();
    let toml = fs::read_to_string(workspace_root().join("docs/parity/cvars.toml")).expect("cvars");
    let listed = parity::parse_category("cvars", &toml).expect("cvars.toml");
    assert!(listed.items.len() >= 735, "{}", listed.items.len());
    assert!(site.docs.cvars >= listed.items.len() && site.docs.cvars >= 740);

    let html = &site.pages["docs/cvars.html"].replace("<wbr>", "");
    let search = site.search();
    let ours = [
        "developer",
        "gl_widescreen_yfov",
        "cl_corpsestay",
        "r_rtx",
        "r_rtx_shadows",
        "r_rtx_reflections",
        "r_rtx_gi",
        "r_rtx_quality",
    ];
    let names = listed.items.iter().map(|i| i.id.as_str()).chain(ours);
    let mut missing = Vec::new();
    for name in names {
        let row = format!("<tr id=\"{name}\"><td><code>{name}</code></td>");
        let found = search
            .get(name)
            .is_some_and(|to| to.contains(&format!("cvars.html#{name}")));
        if !html.contains(&row) || !found {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
    assert!(html.len() < 600 * 1024, "the page has {} bytes", html.len());
}

#[test]
fn code_is_marked_and_every_tag_is_closed() {
    let site = site();
    let mut langs: BTreeMap<String, usize> = BTreeMap::new();
    for (page, html) in &site.pages {
        assert_closed_tags(page, html);
        for (lang, inside) in code_blocks(html) {
            assert_clean_code(page, inside);
            *langs.entry(lang).or_default() += 1;
        }
    }
    for lang in ["py", "rust", "cpp", "go", "toml", "bash"] {
        assert!(langs.contains_key(lang), "no code in {lang}: {langs:?}");
    }
    assert!(langs.values().sum::<usize>() > 2000, "{langs:?}");
    let marked = &site.pages["docs/api/zones.html"];
    for class in ["k", "n", "d"] {
        assert!(
            marked.contains(&format!("<span class=\"{class}\">")),
            "{class}"
        );
    }
}

/// Every address on every page leads to a file, and to a place that is there once. The start page,
/// the game in the browser and the playground come from `web/`, not from here.
#[test]
fn a_table_shows_an_example_once() {
    for (page, html) in &site().pages {
        for table in html.split("<table").skip(1) {
            let table = table.split("</table>").next().expect("a table");
            let mut seen = BTreeSet::new();
            for (_, inside) in code_blocks(table) {
                assert!(seen.insert(inside), "{page}: twice in a table: {inside}");
            }
        }
    }
}

#[test]
fn every_link_leads_somewhere() {
    let site = site();
    let mut ids: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (page, html) in &site.pages {
        let all = extract_attr_values(html, " id");
        let once: BTreeSet<String> = all.iter().cloned().collect();
        assert_eq!(all.len(), once.len(), "{page}: an id stands there twice");
        ids.insert(page, once);
    }
    let mut wrong = BTreeSet::new();
    let mut followed = 0;
    let mut check = |from: &str, link: &str| {
        let outside = ["https://", "http://", "data:", "mailto:"];
        if outside.iter().any(|o| link.starts_with(o)) {
            return;
        }
        followed += 1;
        let (path, place) = link.split_once('#').unwrap_or((link, ""));
        let path = path.split('?').next().unwrap_or("");
        // The path below `out`.
        let mut at: Vec<&str> = from.split('/').collect();
        if !path.is_empty() {
            at.pop();
        }
        for part in path.split('/').filter(|p| !p.is_empty()) {
            match part {
                "." => {}
                ".." => assert!(at.pop().is_some(), "{from}: {link} leaves the site"),
                part => at.push(part),
            }
        }
        let mut to = at.join("/");
        if ["", "play", "playground"].contains(&to.as_str()) {
            return;
        }
        if path.ends_with(['/', '.']) {
            to.push_str("/index.html");
        }
        let there = site.out.join(&to).is_file();
        // Browsers read the text behind `%`.
        let place = place.replace("%20", " ");
        let known = place.is_empty() || ids.get(to.as_str()).is_some_and(|i| i.contains(&place));
        if !there || !known {
            wrong.insert(format!("{from}: {link}"));
        }
    };
    for (page, html) in &site.pages {
        for attr in [" href", " src", " data-from"] {
            for link in extract_attr_values(html, attr) {
                // Filled in by the script of the page.
                if page == "mods/index.html" && link == "#" {
                    continue;
                }
                check(page, &link.replace("&amp;", "&"));
            }
        }
    }
    for places in site.search().values() {
        for place in places {
            check("docs/index.html", place);
        }
    }
    for (_, new, _) in docs::MOVED {
        check("docs/index.html", new);
    }
    assert!(wrong.is_empty(), "{} are wrong: {wrong:#?}", wrong.len());
    assert!(followed > 10_000, "{followed}");
}

#[test]
fn the_text_is_for_everybody() {
    let site = site();
    let mut files: Vec<(String, String)> = site.pages.clone().into_iter().collect();
    for name in [
        "docs/ai-prompt.txt",
        "llms.txt",
        "llms-full.txt",
        "docs/search.json",
    ] {
        files.push((name.to_string(), site.text(name)));
    }
    let never = [
        // Folders of the people who work on it.
        "C:/Users",
        "C:\\Users",
        "D:/cs16",
        "D:\\cs16",
        "/home/",
        "cs16-feel",
        // The old name.
        "cs16-rs",
        // What no page should promise.
        "1-to-1",
        "1:1 ",
        "Polyglot",
        "Mintlify",
        "blazing",
    ];
    let mut wrong = Vec::new();
    for (name, text) in &files {
        for word in never {
            if let Some(at) = text.find(word) {
                let from = (0..=at.saturating_sub(40))
                    .rev()
                    .find(|i| text.is_char_boundary(*i));
                let shown: String = text[from.unwrap_or(0)..].chars().take(100).collect();
                wrong.push(format!("{name}: {word}: {shown}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_prompt_for_an_ai_has_the_rules_and_every_event_and_stays_small() {
    let site = site();
    let prompt = site.text("docs/ai-prompt.txt");
    assert!(prompt.len() <= 120 * 1024, "{} bytes", prompt.len());
    assert_eq!(prompt, site.text("llms-full.txt"));
    let rules = fs::read_to_string(workspace_root().join("docs/api/ai-rules.md")).expect("rules");
    assert!(prompt.starts_with(rules.replace("\r\n", "\n").trim_end()));
    for hook in HookId::ALL {
        assert!(prompt.contains(hook.as_name()), "{}", hook.as_name());
    }
    let list = site.text("llms.txt");
    assert!(list.starts_with("# ") && list.contains("llms-full.txt"));
}

#[test]
fn the_plugins_are_all_there_with_their_source() {
    let site = site();
    let expected = collect_expected_mod_ids(&workspace_root());
    assert!(expected.len() >= 13, "{}", expected.len());
    assert_eq!(site.mods.total_plugins, expected.len());
    let html = &site.pages["mods/index.html"];
    assert!(html.contains("<body class=\"docs\">") && html.contains("<header class=\"top\">"));
    let list = site.json("mods/plugins.json");
    let list = list.as_array().expect("a list");
    let ids: BTreeSet<String> = list
        .iter()
        .map(|p| p["id"].as_str().unwrap().into())
        .collect();
    assert_eq!(ids, expected);
    for plugin in list {
        let id = plugin["id"].as_str().expect("an id");
        for field in ["name", "category", "lang", "summary", "download_url"] {
            assert!(
                plugin[field].as_str().is_some_and(|t| !t.is_empty()),
                "{id}: {field}"
            );
        }
        assert!(plugin["playground_compatible"].is_boolean(), "{id}");
        let files = plugin["source_files"].as_array().expect("files");
        assert!(
            files
                .iter()
                .any(|f| !f["content"].as_str().unwrap().is_empty()),
            "{id}"
        );
        let file = plugin["download_url"]
            .as_str()
            .unwrap()
            .trim_start_matches("./");
        assert!(site.out.join("mods").join(file).is_file(), "{id}: {file}");
        assert!(html.contains(&format!("../playground/?mod={id}")), "{id}");
        let code = plugin["playground_code"].as_str().expect("code");
        PySourceSyntaxCheck::check("plugin.py", code).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    // The same list stands in the page, for a page that is opened from a folder.
    let at = html
        .split("type=\"application/json\">")
        .nth(1)
        .expect("the list in the page");
    let inside = at.split("</script>").next().expect("its end");
    let inside: serde_json::Value = serde_json::from_str(inside).expect("a list");
    assert_eq!(inside.as_array().map(Vec::len), Some(expected.len()));
}

#[test]
fn the_scripts_are_right_and_the_highlighter_lets_no_html_through() {
    let site = site();
    for js in ["docs/docs.js", "docs/designer.js", "mods/mods.js"] {
        let status = Command::new("node")
            .arg("--check")
            .arg(site.out.join(js))
            .status();
        assert!(status.expect("node").success(), "{js}");
    }
    let hl_smoke = Command::new("node")
        .args([
            "-e",
            r#"
const fs = require('fs');
const vm = require('vm');
const src = fs.readFileSync(process.argv[1], 'utf8');
const ctx = { window: {}, document: { addEventListener() {} } };
ctx.globalThis = ctx;
vm.runInNewContext(src, ctx);
const hl = ctx.window.Cs16Highlight;
if (!hl || typeof hl.highlightCode !== 'function') throw new Error('missing Cs16Highlight');
const samples = {
  py: '@mod.hook("player_spawn")\ndef f(ev): return 1 # hi',
  rust: '#[cs_mod_init]\npub fn init() -> i32 { 0 }',
  cpp: '#include <amxmodx>\nint32_t x = 1;',
  go: '//go:build wasm\npackage main\nfunc main() {}',
  pawn: '#include <amxmodx>\npublic plugin_init() { return PLUGIN_HANDLED; }',
  toml: '[mod]\nid = "vip" # ok\nenabled = true',
  bash: 'export X=1\ncargo xtask build-docs --out dist/web',
  json: '{"k": "v", "n": 42, "ok": true}',
  cfg: 'bind "w" "+forward"; r_fsr 0 // vanilla'
};
for (const [lang, code] of Object.entries(samples)) {
  const out = hl.highlightCode(code, lang);
  if (!out.includes('class="tok-')) throw new Error('no tokens for ' + lang);
}
const xss = hl.highlightCode('#include <script>alert(1)</script>', 'cpp');
if (xss.includes('<script>')) throw new Error('XSS leak in JS highlighter');
"#,
        ])
        .arg(site.out.join("mods/mods.js"))
        .status()
        .expect("invoke node Cs16Highlight smoke test");
    assert!(
        hl_smoke.success(),
        "live JS Cs16Highlight smoke test failed"
    );
}

/// `docs_js.mjs`: light and dark, languages, filters, search and its keys, and the designer, whose
/// plugins the Python of the server reads here.
#[test]
fn the_scripts_do_what_the_page_says() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/docs_js.mjs");
    let run = Command::new("node")
        .arg(script)
        .arg(&site().out)
        .output()
        .expect("node");
    let errors = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{errors}");
    let plugins: Vec<String> = serde_json::from_slice(&run.stdout).expect("a list of plugins");
    assert_eq!(plugins.len(), 10);
    for code in plugins {
        let read = PySourceSyntaxCheck::check("plugin.py", &code);
        let read = read.unwrap_or_else(|e| panic!("{e}\n{code}"));
        assert_eq!(read.chat_command_count, 1, "{code}");
        assert!(
            read.meta.permissions.is_some_and(|p| !p.is_empty()),
            "{code}"
        );
    }
}

/// Dark is the style sheet itself, light is chosen; each page has the button and sets the choice
/// before it is drawn.
#[test]
fn every_page_can_be_light_or_dark() {
    let site = site();
    let css = site.text("site.css");
    assert!(css.contains("[data-theme=\"light\"]") || css.contains("[data-theme=light]"));
    let colors = |css: &str| {
        let words = css.split(['{', ';', ' ', '\n', ')', ',']);
        let hex = words.filter(|w| w.starts_with('#') && w.len() > 3);
        hex.filter(|w| w[1..].chars().all(|c| c.is_ascii_hexdigit()))
            .count()
    };
    assert_eq!(
        colors(&site.text("mods/mods.css")),
        0,
        "mods.css has colors of its own"
    );
    let moved: BTreeSet<String> = docs::MOVED
        .iter()
        .map(|m| format!("docs/{}", m.0))
        .collect();
    for (page, html) in &site.pages {
        if moved.contains(page) {
            assert!(html.contains("http-equiv=\"refresh\""), "{page}");
            continue;
        }
        assert!(html.contains("data-theme-switch"), "{page}");
        assert!(
            html.contains("localStorage.getItem(\"rs16-theme\")"),
            "{page}"
        );
        assert!(html.contains("<dialog class=\"find\""), "{page}");
        assert!(
            html.contains("site.css\">") && html.contains("docs/docs.js\""),
            "{page}"
        );
        let servers = ["<script src=\"http", "<link rel=\"stylesheet\" href=\"http"];
        assert!(
            !servers.iter().any(|s| html.contains(s)),
            "{page} loads from another server"
        );
    }
}

#[test]
fn cli_supports_both_build_docs_and_docs_build_subcommands() {
    let root = workspace_root();
    for command in ["build-docs", "docs-build"] {
        let out = fresh_temp_dir(command);
        let run = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&root)
            .args([command, "--out"])
            .arg(&out)
            .output()
            .unwrap_or_else(|e| panic!("xtask {command}: {e}"));
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "xtask {command}: {said}");
        for file in [
            "site.css",
            "icons/icon-192.png",
            "llms.txt",
            "docs/index.html",
            "docs/events.html",
            "docs/hooks.html",
            "docs/api/index.html",
            "docs/api/zones.html",
            "docs/guide/deployment.html",
            "docs/search.json",
            "docs/ai-prompt.txt",
            "mods/index.html",
        ] {
            assert!(
                out.join(file).is_file(),
                "xtask {command} did not write {file}"
            );
        }
        let _ = fs::remove_dir_all(&out);
    }
}

#[test]
fn copy_web_subdirs_stages_playground_and_mods_hub_discovers_future_gamemodes() {
    let temp = fresh_temp_dir("staging_and_dynamic");
    let fake_web = temp.join("web");
    let fake_out = temp.join("dist_web");
    fs::create_dir_all(fake_web.join("playground/assets")).unwrap();
    fs::create_dir_all(fake_web.join("icons")).unwrap();
    fs::write(
        fake_web.join("playground/index.html"),
        "<h1>Playground</h1>",
    )
    .unwrap();
    fs::write(
        fake_web.join("playground/playground.js"),
        "console.log('ok');",
    )
    .unwrap();
    fs::write(fake_web.join("playground/assets/sample.txt"), "demo").unwrap();
    fs::write(fake_web.join("icons/icon-192.png"), "png").unwrap();

    let copied =
        mods_hub_gen::copy_web_subdirs(&fake_web, &fake_out).expect("copy_web_subdirs succeeds");
    assert_eq!(copied, 3);
    assert!(fake_out.join("playground/index.html").is_file());
    assert!(fake_out.join("playground/playground.js").is_file());
    assert!(fake_out.join("playground/assets/sample.txt").is_file());
    assert!(!fake_out.join("icons/icon-192.png").exists());

    // Synthetic workspace proving Retakes + Multi-1v1 Arena auto-discovery works seamlessly.
    let fake_ws = temp.join("ws");
    fs::create_dir_all(fake_ws.join("mods/gamemodes/retakes/src")).unwrap();
    fs::write(
        fake_ws.join("mods/gamemodes/retakes/mod.toml"),
        "[mod]\nid = \"retakes\"\nname = \"Competitive Retakes\"\nversion = \"1.0.0\"\napi_version = 2\nside = \"server\"\nentry_server = \"server.wasm\"\npermissions = [\"entities\", \"messages\", \"weapons\"]\n",
    )
    .unwrap();
    fs::write(
        fake_ws.join("mods/gamemodes/retakes/src/lib.rs"),
        "//! Post-plant bombsite retakes.\npub fn dummy() {}\n",
    )
    .unwrap();
    fs::write(
        fake_ws.join("mods/gamemodes/multi_1v1.py"),
        "from cs16 import mod\n@mod.info(id=\"multi_1v1\", name=\"Multi-1v1 Arena\", version=\"1.0.0\", description=\"1v1 ladder duels\")\ndef _meta(): pass\n",
    )
    .unwrap();

    let stats = mods_hub_gen::generate_mods_hub_with_root(&fake_ws, &fake_out)
        .expect("dynamic mods discovery succeeds");
    assert_eq!(stats.total_plugins, 2);
    assert_eq!(stats.gamemodes, 2);
    assert_eq!(stats.python_plugins, 1);

    let json = fs::read_to_string(fake_out.join("mods/plugins.json")).unwrap();
    assert!(json.contains("\"id\":\"retakes\""));
    assert!(json.contains("\"id\":\"multi_1v1\""));
    assert!(fake_out.join("mods/downloads/multi_1v1.py").is_file());

    let _ = fs::remove_dir_all(&temp);
}

/// `ev.arg1` is the first argument and `ev.args` the whole line, as the server fills them:
/// `[command, argv[1], argv.join(" ")]`.
#[test]
fn gap_215_the_arguments_of_a_command_and_the_flags_of_the_server_are_told() {
    let html = &site().pages["docs/events.html"];
    let from = html.find("id=\"client_command\"").expect("the event");
    let event = &html[from..from + html[from..].find("</section>").expect("its end")];
    let row = |field: &str| {
        let at = event
            .find(&format!("<code>{field}</code>"))
            .expect("a field");
        event[at..].split("</tr>").next().expect("a row")
    };
    assert!(row("ev.arg1").contains("first argument") && row("ev.arg1").contains("str 1"));
    assert!(row("ev.args").contains("whole command line") && row("ev.args").contains("str 2"));
    let from = html.find("id=\"client_connect\"").expect("the event");
    let event = &html[from..from + html[from..].find("</section>").expect("its end")];
    assert!(event.contains("<code>ev.name</code>") && event.contains("str 0"));

    let root = workspace_root();
    let deployment_md =
        fs::read_to_string(root.join("docs/DEPLOYMENT.md")).expect("read docs/DEPLOYMENT.md");
    for flag in [
        "--admin",
        "--plugins-toml",
        "--webtransport-port",
        "--wt-cert",
        "--wt-key",
        "--import-amxx",
        "--out-dir",
        "--embed-web",
        "--sys-ticrate",
        "--replay-rounds",
        "--walk-game",
        "--relay-no-rcon",
        "-pingboost",
        "-game",
        "-nomaster",
        "-insecure",
        "/api/server-info",
        "/api/mods",
    ] {
        assert!(
            deployment_md.contains(flag),
            "docs/DEPLOYMENT.md missing documented flag/endpoint `{flag}`"
        );
    }
}
