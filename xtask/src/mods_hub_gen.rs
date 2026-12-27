//! Static GitHub Pages `/mods/` Plugin Hub generator for `rs16`.
//!
//! Dynamically scans `mods/std/`, `mods/community/`, and `mods/gamemodes/` on disk so all
//! built-in Standard, Community, and Gamemode plugins (including future plugins merged into
//! those directories such as `retakes` and `multi_1v1.py`) are indexed automatically into:
//! - `<out_dir>/mods/index.html` — the plugins with a filter and a view of their source
//! - `<out_dir>/mods/mods.css` & `<out_dir>/mods/mods.js`
//! - `<out_dir>/mods/plugins.json` — Cross-worker JSON catalog consumed by `/playground/?mod=<id>`
//! - `<out_dir>/mods/downloads/*` — Ready-to-download `.py`, `.csmod`, and source bundles

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use cs_mod_api::{CsModArchive, ModManifest};
use cs_mod_py::PySourceSyntaxCheck;
use serde::Serialize;

use crate::docs::page::{self, escape as html_escape};
use crate::docs::{read_text, workspace_root};
use crate::syntax_hl::HIGHLIGHTER_JS;

/// Summary metrics returned by [`generate_mods_hub`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsHubStats {
    pub total_plugins: usize,
    pub standard: usize,
    pub community: usize,
    pub gamemodes: usize,
    pub python_plugins: usize,
}

#[derive(Debug, Clone, Serialize)]
struct SourceFileEntry {
    path: String,
    content: String,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredPlugin {
    id: String,
    name: String,
    category: String,
    category_label: String,
    lang: String,
    lang_key: String,
    version: String,
    side: String,
    summary: String,
    permissions: Vec<String>,
    source_files: Vec<SourceFileEntry>,
    download_url: String,
    source_download_url: Option<String>,
    playground_compatible: bool,
    playground_code: String,
}

/// Generates the full `/mods/` Plugin Hub into `<out_dir>/mods/` using the auto-detected workspace root.
pub fn generate_mods_hub(out_dir: &Path) -> Result<ModsHubStats, String> {
    let root = workspace_root();
    generate_mods_hub_with_root(&root, out_dir)
}

/// Generates the full `/mods/` Plugin Hub into `<out_dir>/mods/` scanning `workspace_root/mods/`.
pub fn generate_mods_hub_with_root(
    workspace_root: &Path,
    out_dir: &Path,
) -> Result<ModsHubStats, String> {
    let mods_out = out_dir.join("mods");
    let downloads_out = mods_out.join("downloads");
    fs::create_dir_all(&downloads_out).map_err(|e| io_err(&downloads_out, &e))?;

    let categories = [
        ("std", "standard", "Standard"),
        ("community", "community", "Community"),
        ("gamemodes", "gamemodes", "Gamemodes"),
    ];

    let mut plugins = Vec::new();
    for (dir_name, cat_key, cat_label) in categories {
        let dir = workspace_root.join("mods").join(dir_name);
        if !dir.is_dir() {
            continue;
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| io_err(&dir, &e))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        entries.sort();

        for path in entries {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // `NAME_test.py` holds the tests of `NAME.py`.
            if path.is_file() && name.ends_with(".py") && !name.ends_with("_test.py") {
                plugins.push(load_python_file_plugin(
                    workspace_root,
                    &path,
                    cat_key,
                    cat_label,
                    &downloads_out,
                )?);
            } else if path.is_dir() && path.join("mod.toml").is_file() {
                plugins.push(load_directory_plugin(
                    workspace_root,
                    &path,
                    cat_key,
                    cat_label,
                    &downloads_out,
                )?);
            }
        }
    }

    let standard = plugins.iter().filter(|p| p.category == "standard").count();
    let community = plugins.iter().filter(|p| p.category == "community").count();
    let gamemodes = plugins.iter().filter(|p| p.category == "gamemodes").count();
    let python_plugins = plugins.iter().filter(|p| p.playground_compatible).count();

    let plugins_json = encode_plugins_json(&plugins)?;
    let index_html = render_mods_index_html(&plugins, &plugins_json);

    let mods_js = format!("{HIGHLIGHTER_JS}\n{MODS_JS}");
    write_text(&mods_out.join("plugins.json"), &plugins_json)?;
    write_text(&mods_out.join("mods.css"), MODS_CSS)?;
    write_text(&mods_out.join("mods.js"), &mods_js)?;
    write_text(&mods_out.join("index.html"), &index_html)?;

    Ok(ModsHubStats {
        total_plugins: plugins.len(),
        standard,
        community,
        gamemodes,
        python_plugins,
    })
}

/// Recursively copies every non-`icons` subdirectory under `web_src` (such as `web/playground/**`)
/// into `out_dir/<subdir>/**` so sibling features deploy automatically with `cargo xtask web-build`.
pub fn copy_web_subdirs(web_src: &Path, out_dir: &Path) -> Result<usize, String> {
    if !web_src.is_dir() {
        return Ok(0);
    }
    let mut copied = 0usize;
    let mut dirs: Vec<PathBuf> = fs::read_dir(web_src)
        .map_err(|e| io_err(web_src, &e))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    for dir in dirs {
        let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name == "icons" || crate::site::SITE_ONLY_DIRS.contains(&name) {
            continue;
        }
        let dst = out_dir.join(name);
        copied += copy_dir_recursive(&dir, &dst)?;
    }
    Ok(copied)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|e| io_err(dst, &e))?;
    let mut copied = 0usize;
    let mut entries: Vec<PathBuf> = fs::read_dir(src)
        .map_err(|e| io_err(src, &e))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name() else {
            continue;
        };
        let target = dst.join(name);
        if path.is_dir() {
            copied += copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target).map_err(|e| io_err(&path, &e))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// What a Python plugin may do that does not say what it needs.
fn usual_permissions() -> Vec<String> {
    let usual = cs_mod_py::standalone_fallback_python_permissions().names();
    usual.into_iter().map(str::to_string).collect()
}

fn load_python_file_plugin(
    _workspace_root: &Path,
    py_path: &Path,
    cat_key: &str,
    cat_label: &str,
    downloads_out: &Path,
) -> Result<DiscoveredPlugin, String> {
    let file_name = py_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("plugin.py");
    let stem = py_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("plugin");
    let content = read_text(py_path)?;

    let (id, name, version, summary, permissions) =
        match PySourceSyntaxCheck::check(file_name, &content) {
            Ok(report) => {
                let id = report
                    .meta
                    .id
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| stem.to_string());
                let name = report
                    .meta
                    .name
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| title_case_slug(&id));
                let version = report
                    .meta
                    .version
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "1.0.0".to_string());
                let summary = report
                    .meta
                    .description
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| infer_summary_from_source(&id, &name, &content));
                let perms = report.meta.permissions.unwrap_or_else(usual_permissions);
                (id, name, version, summary, perms)
            }
            Err(_) => (
                stem.to_string(),
                title_case_slug(stem),
                "1.0.0".to_string(),
                infer_summary_from_source(stem, &title_case_slug(stem), &content),
                usual_permissions(),
            ),
        };

    let dl_name = format!("{}.py", slugify_underscore(&id));
    fs::write(downloads_out.join(&dl_name), &content)
        .map_err(|e| io_err(&downloads_out.join(&dl_name), &e))?;

    Ok(DiscoveredPlugin {
        id,
        name,
        category: cat_key.to_string(),
        category_label: cat_label.to_string(),
        lang: "Python 3".to_string(),
        lang_key: "py".to_string(),
        version,
        side: "server".to_string(),
        summary,
        permissions,
        source_files: vec![SourceFileEntry {
            path: file_name.to_string(),
            content: content.clone(),
        }],
        download_url: format!("./downloads/{dl_name}"),
        source_download_url: None,
        playground_compatible: true,
        playground_code: content,
    })
}

fn load_directory_plugin(
    workspace_root: &Path,
    dir: &Path,
    cat_key: &str,
    cat_label: &str,
    downloads_out: &Path,
) -> Result<DiscoveredPlugin, String> {
    let manifest_path = dir.join("mod.toml");
    let manifest_raw = read_text(&manifest_path)?;
    let manifest = ModManifest::parse_toml(&manifest_raw)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;

    let (lang, lang_key, primary_rel) = detect_dir_language(dir);
    let mut source_files = Vec::new();
    let mut primary_content = String::new();

    let candidate_files = [
        primary_rel.as_str(),
        "client/src/lib.rs",
        "mod.toml",
        "lang.toml",
        "Cargo.toml",
        "go.mod",
    ];
    for rel in candidate_files {
        if rel.is_empty() {
            continue;
        }
        let full = dir.join(rel);
        if full.is_file()
            && !source_files.iter().any(|s: &SourceFileEntry| s.path == rel)
            && let Ok(text) = read_text(&full)
        {
            if rel == primary_rel {
                primary_content = text.clone();
            }
            source_files.push(SourceFileEntry {
                path: rel.to_string(),
                content: text,
            });
        }
    }

    let safe_id = slugify_underscore(&manifest.id);
    let primary_ext = Path::new(&primary_rel)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("txt");
    let src_dl_name = format!("{safe_id}_source.{primary_ext}");
    let src_to_write = if primary_content.is_empty() {
        manifest_raw.clone()
    } else {
        primary_content.clone()
    };
    fs::write(downloads_out.join(&src_dl_name), &src_to_write)
        .map_err(|e| io_err(&downloads_out.join(&src_dl_name), &e))?;

    let playground_compatible = lang_key == "py";
    let (download_url, source_download_url) = if playground_compatible {
        let py_dl = format!("{safe_id}.py");
        fs::write(downloads_out.join(&py_dl), &src_to_write)
            .map_err(|e| io_err(&downloads_out.join(&py_dl), &e))?;
        (format!("./downloads/{py_dl}"), None)
    } else {
        let csmod_name = format!("{safe_id}.csmod");
        let csmod_dst = downloads_out.join(&csmod_name);
        if stage_or_pack_csmod(workspace_root, dir, &manifest, &csmod_dst)? {
            (
                format!("./downloads/{csmod_name}"),
                Some(format!("./downloads/{src_dl_name}")),
            )
        } else {
            (format!("./downloads/{src_dl_name}"), None)
        }
    };

    let mut permissions: Vec<String> = manifest
        .permissions
        .names()
        .into_iter()
        .map(str::to_string)
        .collect();
    for host in &manifest.http_hosts {
        permissions.push(format!("http:{host}"));
    }

    let summary = curated_or_inferred_summary(&manifest.id, &manifest.name, &primary_content);
    let playground_code = if playground_compatible {
        src_to_write
    } else {
        starter_python_equivalent(&manifest.id, &manifest.name)
    };

    Ok(DiscoveredPlugin {
        id: manifest.id,
        name: manifest.name,
        category: cat_key.to_string(),
        category_label: cat_label.to_string(),
        lang,
        lang_key,
        version: manifest.version,
        side: manifest.side.as_str().to_string(),
        summary,
        permissions,
        source_files,
        download_url,
        source_download_url,
        playground_compatible,
        playground_code,
    })
}

fn detect_dir_language(dir: &Path) -> (String, String, String) {
    if dir.join("src/lib.rs").is_file() {
        ("Rust".into(), "rust".into(), "src/lib.rs".into())
    } else if dir.join("main.cpp").is_file() {
        ("C++20".into(), "cpp".into(), "main.cpp".into())
    } else if dir.join("main.go").is_file() {
        ("Go".into(), "go".into(), "main.go".into())
    } else if dir.join("main.py").is_file() {
        ("Python 3".into(), "py".into(), "main.py".into())
    } else {
        ("Rust".into(), "rust".into(), "mod.toml".into())
    }
}

fn stage_or_pack_csmod(
    workspace_root: &Path,
    mod_dir: &Path,
    manifest: &ModManifest,
    dst: &Path,
) -> Result<bool, String> {
    let prebuilt = workspace_root
        .join("dist/mods")
        .join(format!("{}.csmod", manifest.id));
    if prebuilt.is_file() {
        fs::copy(&prebuilt, dst).map_err(|e| io_err(&prebuilt, &e))?;
        return Ok(true);
    }

    let server_wasm = manifest
        .entry_server
        .as_deref()
        .map(|rel| mod_dir.join(rel))
        .filter(|p| p.is_file());
    let client_wasm = manifest
        .entry_client
        .as_deref()
        .map(|rel| mod_dir.join(rel))
        .filter(|p| p.is_file());
    if server_wasm.is_none() && client_wasm.is_none() {
        return Ok(false);
    }

    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert(
        "mod.toml".to_string(),
        fs::read(mod_dir.join("mod.toml")).map_err(|e| io_err(&mod_dir.join("mod.toml"), &e))?,
    );
    if let (Some(rel), Some(path)) = (manifest.entry_server.as_deref(), server_wasm) {
        files.insert(
            rel.to_string(),
            fs::read(&path).map_err(|e| io_err(&path, &e))?,
        );
    }
    if let (Some(rel), Some(path)) = (manifest.entry_client.as_deref(), client_wasm) {
        files.insert(
            rel.to_string(),
            fs::read(&path).map_err(|e| io_err(&path, &e))?,
        );
    }
    let lang_path = mod_dir.join("lang.toml");
    if lang_path.is_file() {
        files.insert(
            "lang.toml".to_string(),
            fs::read(&lang_path).map_err(|e| io_err(&lang_path, &e))?,
        );
    }
    for asset_rel in &manifest.assets {
        let candidate = mod_dir.join("assets").join(asset_rel);
        if candidate.is_file() {
            files.insert(
                format!("assets/{asset_rel}"),
                fs::read(&candidate).map_err(|e| io_err(&candidate, &e))?,
            );
        }
    }

    let archive_bytes =
        CsModArchive::write_zip(files.iter().map(|(k, v)| (k.as_str(), v.as_slice())))
            .map_err(|e| format!("failed to pack {}.csmod: {e}", manifest.id))?;
    fs::write(dst, archive_bytes).map_err(|e| io_err(dst, &e))?;
    Ok(true)
}

fn curated_or_inferred_summary(id: &str, name: &str, src: &str) -> String {
    let known = match id {
        "std_admin" => {
            "Commands and menus for admins: kick, ban, slap, slay, change the map, set cvars and write to everybody."
        }
        "std_mapmanager" => {
            "Players choose the next map: /rtv, /nominate, /nextmap, and a vote at the end of each map."
        }
        "std_restmenu" => {
            "A menu that forbids weapons (/restmenu), and one AWP for each team while few people play."
        }
        "std_statsx" => {
            "Ranks that stay after a restart: /rank, /top15, /me, /hp, /statsme, and messages about many kills in a row."
        }
        "csdm" => {
            "Deathmatch: who dies is back after 1.5 seconds, protected for a moment, with a menu of weapons (/guns)."
        }
        "gungame" => {
            "26 levels with a weapon each. A kill leads to the next one, a kill with the knife steals a level."
        }
        "semiclip" => "Players of one team walk through each other, and fade when they are close.",
        "zombie_plague" => {
            "One player becomes a zombie and infects the others. Three classes of zombies, a shop, frost grenades and laser mines."
        }
        "retakes" => {
            "The bomb is planted: 3 terrorists hold the place against 4 counter-terrorists. With menus of weapons, and teams that change."
        }
        _ => return infer_summary_from_source(id, name, src),
    };
    known.to_string()
}

fn infer_summary_from_source(id: &str, name: &str, src: &str) -> String {
    for line in src.lines().take(12) {
        let t = line.trim();
        let cleaned = t
            .strip_prefix("//!")
            .or_else(|| t.strip_prefix("//"))
            .or_else(|| t.strip_prefix('#'))
            .map(str::trim);
        if let Some(comment) = cleaned
            && !comment.is_empty()
            && !comment.contains("SPDX")
            && !comment.starts_with("go:build")
            && !comment.starts_with("Copyright")
        {
            return comment.to_string();
        }
    }
    format!("The plugin {name} ({id}).")
}

fn starter_python_equivalent(id: &str, name: &str) -> String {
    match id {
        "csdm" => r#"# Live Playground Starter Equivalent: Counter-Strike Deathmatch (CSDM)
from cs16 import mod, vfx, Color, HookAction, Armor, Menu

@mod.info(id="csdm_playground", name="CSDM Quick Respawn", version="1.0.0")
def _meta():
    pass

def on_gun_pick(player, info):
    player.strip_weapons(keep_knife=True)
    player.give_item(info)
    player.give_item("weapon_deagle")
    player.set_armor(100, Armor.VESTHELM)
    player.chat(f"{Color.GREEN}[CSDM]{Color.DEFAULT} Equipped {info.replace('weapon_', '').upper()}!")

@mod.chat_command("/guns", "!guns")
def cmd_guns(player, args):
    menu = Menu("\\yCSDM Weapon Menu", callback=on_gun_pick)
    menu.add_item("AK-47 + Deagle", "weapon_ak47")
    menu.add_item("M4A1 + Deagle", "weapon_m4a1")
    menu.add_item("AWP + Deagle", "weapon_awp")
    menu.show(player)
    return HookAction.SUPERCEDE

@mod.hook("player_killed", phase="post")
def on_killed(ev):
    victim = ev.victim
    mod.set_timer(1.5, lambda _arg=0: victim.respawn())
    if ev.killer and not ev.team_kill:
        ev.killer.set_health(min(ev.killer.health + 20, 100.0))
        vfx.shockwave_ring(ev.victim.origin, 150.0, (255, 190, 40, 220))
"#
        .to_string(),
        "gungame" => r#"# Live Playground Starter Equivalent: GunGame Weapon Ladder
from cs16 import mod, vfx, Color, HookAction, Armor

LADDER = ["weapon_glock18", "weapon_deagle", "weapon_mp5navy", "weapon_ak47", "weapon_m4a1", "weapon_awp", "weapon_knife"]
levels = {}

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    lvl = levels.get(ev.player.slot, 0)
    ev.player.strip_weapons(keep_knife=True)
    ev.player.give_item(LADDER[min(lvl, len(LADDER) - 1)])
    ev.player.set_armor(100, Armor.VESTHELM)

@mod.hook("player_killed", phase="post")
def on_kill(ev):
    if ev.killer and not ev.team_kill:
        lvl = min(levels.get(ev.killer.slot, 0) + 1, len(LADDER) - 1)
        levels[ev.killer.slot] = lvl
        ev.killer.strip_weapons(keep_knife=True)
        ev.killer.give_item(LADDER[lvl])
        vfx.shockwave_ring(ev.killer.origin, 180.0, (0, 220, 255, 230))
        ev.killer.dhud(f"GUNGAME LEVEL {lvl + 1}/{len(LADDER)}", y=0.22, rgb=(255, 210, 60))
"#
        .to_string(),
        "zombie_plague" => r#"# Live Playground Starter Equivalent: Zombie Plague Biohazard
from cs16 import mod, vfx, Color, HookAction, RenderFx, RenderMode

zombies = set()

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    if ev.player.slot in zombies:
        ev.player.set_max_health(600.0)
        ev.player.set_health(600.0)
        ev.player.set_maxspeed(290.0)
        ev.player.set_rendering(RenderFx.GLOW_SHELL, (60, 255, 80), RenderMode.NORMAL, 20)

@mod.chat_command("/infect")
def cmd_infect(player, args):
    zombies.add(player.slot)
    player.set_max_health(600.0)
    player.set_health(600.0)
    player.set_rendering(RenderFx.GLOW_SHELL, (60, 255, 80), RenderMode.NORMAL, 20)
    vfx.shockwave_ring(player.origin, 220.0, (60, 255, 80, 240))
    mod.dhud(f"{player.name} IS A BIOHAZARD ZOMBIE!", y=0.22, rgb=(80, 255, 90))
    return HookAction.SUPERCEDE
"#
        .to_string(),
        "semiclip" => r#"# Live Playground Starter Equivalent: Teammate Semiclip
from cs16 import mod, HookAction

@mod.hook("players_should_collide", phase="pre")
def on_collide(ev):
    if ev.player_a.team == ev.player_b.team:
        ev.should_collide = False
        return HookAction.OVERRIDE
    return HookAction.CONTINUE
"#
        .to_string(),
        "retakes" => r#"# Live Playground Starter Equivalent: Competitive Bombsite Retakes
from cs16 import mod, vfx, Color, HookAction, Armor, Team

@mod.hook("round_start", phase="post")
def on_round(ev):
    site = "A" if (ev.round_num % 2 == 1) else "B"
    mod.dhud(f"RETAKE BOMBSITE {site} — ROUND {ev.round_num}", y=0.2, rgb=(255, 176, 0))

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    p = ev.player
    p.set_armor(100, Armor.VESTHELM)
    p.give_item("weapon_ak47" if p.team == Team.T else "weapon_m4a1")
    p.give_item("weapon_hegrenade")
    if p.team == Team.CT:
        p.set_defuser(True)
"#
        .to_string(),
        _ => format!(
            r#"# Live Playground Starter Equivalent for {name} (`{id}`)
from cs16 import mod, vfx, Color, HookAction, Armor

@mod.info(id="{id}_py", name="{name} (Playground)", version="1.0.0")
def _meta():
    pass

@mod.hook("player_spawn", phase="post")
def on_spawn(ev):
    ev.player.set_armor(100, Armor.VESTHELM)
    ev.player.chat(f"{{Color.GREEN}}[{name}]{{Color.DEFAULT}} Ready!")

@mod.hook("player_killed", phase="post")
def on_kill(ev):
    if ev.killer and not ev.team_kill:
        ev.killer.add_money(300, flash=True)
        vfx.aura_light(ev.killer.origin, radius=18, rgb=(255, 200, 50))
"#
        ),
    }
}

fn title_case_slug(raw: &str) -> String {
    raw.split(['_', '-'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chs = part.chars();
            match chs.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chs.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A name for a file: small letters and digits, everything else is `_`.
fn slugify_underscore(raw: &str) -> String {
    let words = raw.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<String> = words
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        "item".to_string()
    } else {
        words.join("_")
    }
}

/// The list of all plugins. `<` is written as an escape, because the page has the list in a
/// `<script>`.
fn encode_plugins_json(plugins: &[DiscoveredPlugin]) -> Result<String, String> {
    let json = serde_json::to_string(plugins).map_err(|e| format!("plugins.json: {e}"))?;
    Ok(json.replace('<', "\\u003c").replace('>', "\\u003e"))
}

fn render_mods_index_html(plugins: &[DiscoveredPlugin], plugins_json: &str) -> String {
    let mut cards = String::with_capacity(plugins.len() * 900);
    for p in plugins {
        cards.push_str(&card(p));
    }
    let groups = |all: &str, of: fn(&DiscoveredPlugin) -> (&str, &str), data: &str| {
        let mut out = format!(
            "<button type=\"button\" data-{data}-filter=\"all\" aria-pressed=\"true\">{all}</button>"
        );
        let names: BTreeMap<&str, &str> = plugins.iter().map(of).collect();
        for (key, name) in names {
            let count = plugins.iter().filter(|p| of(p).0 == key).count();
            let _ = write!(
                out,
                "<button type=\"button\" data-{data}-filter=\"{}\" aria-pressed=\"false\">{} \
                 ({count})</button>",
                html_escape(key),
                html_escape(name)
            );
        }
        out
    };
    let kinds = groups("All", |p| (&p.category, &p.category_label), "cat");
    let langs = groups("Every language", |p| (&p.lang_key, &p.lang), "lang");
    let head = page::begin(
        "Plugins",
        "Plugins for a Counter-Strike 1.6 server that come with ReStrike: read their source, \
         download them, or try them in the browser.",
        "../",
        "Plugins",
    )
    .replace(
        "</head>",
        "<link rel=\"stylesheet\" href=\"mods.css\">\n</head>",
    );
    let total = plugins.len();
    let end = page::end("../");
    format!(
        r##"{head}<main id="main" class="mods">
<h1>Plugins</h1>
<p>These {total} plugins come with ReStrike. Read how they are made, download them, or try them in the browser. To run one, put the file into a folder and start <code>cs-server --map de_dust2 --mods-dir FOLDER</code>.</p>
<p><input type="search" id="mods-search" class="filter" placeholder="Search names, permissions and source, for example: menu" aria-label="Search the plugins"></p>
<div class="langs" role="group" aria-label="Kind">{kinds}</div>
<div class="langs" role="group" aria-label="Language">{langs}</div>
<p><small id="mods-count">{total} plugins</small></p>
<div class="grid">
{cards}</div>
<p>All of this as data: <a href="plugins.json"><code>plugins.json</code></a>. To write your own, begin with <a href="../docs/">your first plugin</a>.</p>
</main>
<dialog id="source-modal" aria-labelledby="modal-mod-title">
<h2 id="modal-mod-title">Source</h2>
<p id="modal-mod-meta"></p>
<div class="langs" id="modal-file-tabs"></div>
<pre class="code" id="modal-code-view"></pre>
<p><button type="button" class="btn" id="btn-modal-copy">Copy the file</button> <a class="btn" id="btn-modal-download" href="#" download>Download</a> <a class="btn" id="btn-modal-playground" href="../playground/">Open in the playground</a> <button type="button" class="btn" id="btn-modal-close">Close</button></p>
</dialog>
<script id="plugins-bootstrap" type="application/json">{plugins_json}</script>
<script src="mods.js"></script>
{end}"##
    )
}

fn card(p: &DiscoveredPlugin) -> String {
    let file = if p.download_url.ends_with(".csmod") {
        "Download .csmod"
    } else if p.download_url.ends_with(".py") {
        "Download .py"
    } else {
        "Download the source"
    };
    let source = p.source_download_url.as_ref().map_or(String::new(), |url| {
        format!(
            "<a class=\"btn\" href=\"{}\" download>Download the source</a>",
            html_escape(url)
        )
    });
    let play = if p.playground_compatible {
        "Open in the playground"
    } else {
        // The playground runs Python only.
        "Try a small one in Python"
    };
    let words = [&p.id, &p.name, &p.category, &p.lang, &p.summary].map(|w| w.to_lowercase());
    let permissions: Vec<String> = p
        .permissions
        .iter()
        .map(|name| {
            let page = name.split(':').next().unwrap_or(name);
            format!(
                "<a href=\"../docs/permissions.html#{}\"><code>{}</code></a>",
                html_escape(page),
                html_escape(name)
            )
        })
        .collect();
    format!(
        r#"<article class="mod-card" data-mod-id="{id}" data-cat="{cat}" data-lang="{lang_key}" data-filter-text="{words} {plain}">
<h2>{name}</h2>
<p class="type">{lang}, <code>{id}</code> {version}</p>
<p>{summary}</p>
<p class="perm">Permissions: {permissions}</p>
<p class="do"><button type="button" class="btn" data-view-source="{id}">Read the source</button> <a class="btn" href="{url}" download>{file}</a> {source} <a class="btn" href="../playground/?mod={id}" data-open-playground="{id}">{play}</a></p>
</article>
"#,
        id = html_escape(&p.id),
        cat = html_escape(&p.category),
        lang_key = html_escape(&p.lang_key),
        words = html_escape(&words.join(" ")),
        plain = html_escape(&p.permissions.join(" ")),
        name = html_escape(&p.name),
        lang = html_escape(&p.lang),
        version = html_escape(&p.version),
        summary = html_escape(&p.summary),
        permissions = permissions.join(", "),
        url = html_escape(p.download_url.trim_start_matches("./")),
    )
}

fn write_text(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| io_err(path, &e))
}

fn io_err(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

const MODS_CSS: &str = r##"/* What only the page of the plugins has; the rest is in site.css. */
.mods { max-width: 80rem; margin: auto; padding: 2.2rem clamp(1rem, 4vw, 3rem) 4rem; }
.mods .langs { margin: .6rem 0; }
.mods .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 24rem), 1fr)); gap: 1rem; margin: 1rem 0 2rem; }
.mod-card { display: flex; flex-direction: column; padding: 1rem 1.2rem; background: var(--panel); border: 1px solid; border-color: var(--light) var(--dark) var(--dark) var(--light); }
.docs main .mod-card h2 { margin: 0; font-size: 1.2rem; }
.mod-card p { margin: .5rem 0 0; }
.mod-card .perm { font-size: .875rem; color: var(--dim); }
.mod-card .do { display: flex; flex-wrap: wrap; gap: .4rem; margin-top: auto; padding-top: .9rem; }
.mod-card .btn { padding: .3rem .7rem; font-size: .9375rem; }
.mod-card[hidden] { display: none; }
#source-modal { width: min(64rem, calc(100vw - 2rem)); padding: 1rem 1.2rem; color: var(--text); background: var(--panel); border: 1px solid; border-color: var(--light) var(--dark) var(--dark) var(--light); }
#source-modal::backdrop { background: rgb(20 24 17 / .7); }
#source-modal h2 { font-size: 1.3rem; }
#source-modal p { margin: .5rem 0; }
#source-modal .code { max-width: none; max-height: 58vh; margin: .6rem 0; background: var(--well); }
"##;

const MODS_JS: &str = r##"(function () {
  "use strict";

  let plugins = [];
  const byId = new Map();

  function loadBootstrap() {
    const el = document.getElementById("plugins-bootstrap");
    if (el && el.textContent) {
      try {
        const parsed = JSON.parse(el.textContent);
        if (Array.isArray(parsed)) setPlugins(parsed);
      } catch (_) {}
    }
    if (!plugins.length) {
      fetch("./plugins.json")
        .then((r) => r.json())
        .then((data) => { if (Array.isArray(data)) setPlugins(data); })
        .catch(() => {});
    }
  }

  function setPlugins(list) {
    plugins = list;
    byId.clear();
    for (const p of list) byId.set(p.id, p);
  }

  function stagePlaygroundImport(plugin) {
    if (!plugin) return;
    const code =
      plugin.playground_compatible && plugin.source_files && plugin.source_files.length
        ? plugin.source_files[0].content
        : plugin.playground_code || "";
    try {
      localStorage.setItem(
        "cs16_playground_import",
        JSON.stringify({ id: plugin.id, name: plugin.name, code })
      );
    } catch (_) {}
  }

  function highlightSource(raw, filePath) {
    if (window.Cs16Highlight && typeof window.Cs16Highlight.highlightCode === "function") {
      const lang = window.Cs16Highlight.detectLangFromPath(filePath || "");
      /* The classes of site.css in place of those of the highlighter. */
      const names = { kw: "k", str: "s", cmt: "c", num: "n", ty: "d", fn: "d", mac: "d", op: "o", var: "o" };
      return window.Cs16Highlight.highlightCode(raw, lang)
        .replace(/<span class="tok-(\w+)">/g, (_, name) => `<span class="${names[name] || "o"}">`);
    }
    return String(raw || "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function initFilters() {
    const searchEl = document.getElementById("mods-search");
    const countEl = document.getElementById("mods-count");
    const cards = Array.from(document.querySelectorAll(".mod-card"));
    let activeCat = "all";
    let activeLang = "all";

    function apply() {
      const q = (searchEl && searchEl.value ? searchEl.value : "").trim().toLowerCase();
      let shown = 0;
      for (const card of cards) {
        const catOk = activeCat === "all" || card.dataset.cat === activeCat;
        const langOk = activeLang === "all" || card.dataset.lang === activeLang;
        let qOk = !q || (card.dataset.filterText || "").includes(q);
        if (!qOk && q) {
          const p = byId.get(card.dataset.modId);
          if (p && p.source_files) {
            qOk = p.source_files.some((f) => (f.content || "").toLowerCase().includes(q));
          }
        }
        const vis = catOk && langOk && qOk;
        card.hidden = !vis;
        if (vis) shown++;
      }
      if (countEl) countEl.textContent = `${shown} of ${cards.length} plugins`;
    }

    if (searchEl) searchEl.addEventListener("input", apply);
    document.querySelectorAll("[data-cat-filter]").forEach((btn) => {
      btn.addEventListener("click", () => {
        activeCat = btn.dataset.catFilter || "all";
        document.querySelectorAll("[data-cat-filter]").forEach((b) => b.setAttribute("aria-pressed", String(b === btn)));
        apply();
      });
    });
    document.querySelectorAll("[data-lang-filter]").forEach((btn) => {
      btn.addEventListener("click", () => {
        activeLang = btn.dataset.langFilter || "all";
        document.querySelectorAll("[data-lang-filter]").forEach((b) => b.setAttribute("aria-pressed", String(b === btn)));
        apply();
      });
    });
  }

  function initSourceModalAndPlayground() {
    const modal = document.getElementById("source-modal");
    const titleEl = document.getElementById("modal-mod-title");
    const metaEl = document.getElementById("modal-mod-meta");
    const tabsEl = document.getElementById("modal-file-tabs");
    const codeEl = document.getElementById("modal-code-view");
    const copyBtn = document.getElementById("btn-modal-copy");
    const dlBtn = document.getElementById("btn-modal-download");
    const pgBtn = document.getElementById("btn-modal-playground");
    const closeBtn = document.getElementById("btn-modal-close");

    let currentPlugin = null;
    let currentContent = "";

    function selectFile(idx) {
      if (!currentPlugin || !currentPlugin.source_files || !currentPlugin.source_files[idx]) return;
      const sf = currentPlugin.source_files[idx];
      currentContent = sf.content || "";
      codeEl.innerHTML = highlightSource(currentContent, sf.path);
      tabsEl.querySelectorAll("button").forEach((b, i) => b.setAttribute("aria-pressed", String(i === idx)));
    }

    function openSourceModal(id) {
      const p = byId.get(id);
      if (!p || !modal) return;
      currentPlugin = p;
      titleEl.textContent = p.name;
      metaEl.textContent = `${p.lang}, ${p.id} ${p.version}`;
      dlBtn.href = p.download_url;
      pgBtn.href = "../playground/?mod=" + encodeURIComponent(p.id);

      tabsEl.textContent = "";
      (p.source_files || []).forEach((sf, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.textContent = sf.path;
        btn.addEventListener("click", () => selectFile(idx));
        tabsEl.appendChild(btn);
      });
      selectFile(0);
      modal.showModal();
    }

    function closeModal() {
      if (modal) modal.close();
    }

    document.addEventListener("click", (ev) => {
      const viewBtn = ev.target.closest("[data-view-source]");
      if (viewBtn) {
        openSourceModal(viewBtn.dataset.viewSource);
        return;
      }
      const pgLink = ev.target.closest("[data-open-playground]");
      if (pgLink) {
        stagePlaygroundImport(byId.get(pgLink.dataset.openPlayground));
      }
    });

    if (pgBtn) {
      pgBtn.addEventListener("click", () => stagePlaygroundImport(currentPlugin));
    }
    if (copyBtn) {
      copyBtn.addEventListener("click", () => {
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(currentContent).then(() => {
            copyBtn.textContent = "Copied";
            setTimeout(() => { copyBtn.textContent = "Copy the file"; }, 2000);
          }).catch(() => {});
        }
      });
    }
    if (closeBtn) closeBtn.addEventListener("click", closeModal);
    if (modal) {
      modal.addEventListener("click", (ev) => {
        if (ev.target === modal) closeModal();
      });
    }
  }

  document.addEventListener("DOMContentLoaded", () => {
    loadBootstrap();
    initFilters();
    initSourceModalAndPlayground();
  });
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn gap_212_mods_js_bundles_single_pass_highlighter_and_node_exec_has_zero_span_corruption() {
        let out = std::env::temp_dir().join(format!("cs16_gap212_mods_hl_{}", std::process::id()));
        let _ = fs::remove_dir_all(&out);
        let root = workspace_root();
        generate_mods_hub_with_root(&root, &out).expect("generate mods hub");

        let mods_js = fs::read_to_string(out.join("mods/mods.js")).expect("read mods.js");
        assert!(
            mods_js.contains("global.Cs16Highlight") && mods_js.contains("window.Cs16Highlight"),
            "mods.js must bundle and delegate to window.Cs16Highlight"
        );
        assert!(
            !mods_js.contains(r#".replace(/(".*?")"#),
            "mods.js must not run sequential regex .replace() passes over emitted HTML"
        );

        let _ = fs::remove_dir_all(&out);

        // Execute HIGHLIGHTER_JS directly under Node.js ESM on tricky Python, C++, and Rust snippets.
        let js_script = format!(
            r#"
globalThis.window = globalThis;
{highlighter}
const hl = globalThis.Cs16Highlight;
if (!hl || typeof hl.highlightCode !== "function") {{
  throw new Error("Cs16Highlight missing");
}}

const cases = [
  {{
    lang: "py",
    src: 'def greet(x):\n    """class def "foo" <script>&"""\n    s = \'class="tok-str"\'\n    return "foo" if x < 10 and x > 0 else s & "bar"\n',
  }},
  {{
    lang: "cpp",
    src: '#include <vector>\nconst char* msg = "class return <a & b>";\nint main() {{ return 0; }}\n',
  }},
  {{
    lang: "rust",
    src: 'fn check<\'a>(s: &\'a str) -> bool {{\n    let q = \'x\';\n    s == "fn struct <T> & \\"class\\"" && q == \'x\'\n}}\n',
  }},
];

function decodeEntities(s) {{
  return s
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&");
}}

for (const c of cases) {{
  const html = hl.highlightCode(c.src, c.lang);
  if (!html.includes('<span class="tok-')) {{
    throw new Error(`no token spans emitted for ${{c.lang}}: ${{html}}`);
  }}
  if (html.includes("<span <span") || html.includes('class="<span')) {{
    throw new Error(`corrupted nested span HTML for ${{c.lang}}: ${{html}}`);
  }}
  // Validate every tag is either <span class="tok-..."> or </span> with balanced depth 0..1.
  let depth = 0;
  let plain = "";
  let i = 0;
  while (i < html.length) {{
    if (html[i] === "<") {{
      const close = html.indexOf(">", i);
      if (close < 0) throw new Error(`unclosed tag in ${{c.lang}}`);
      const tag = html.slice(i, close + 1);
      if (/^<span class="tok-(kw|ty|fn|str|num|cmt|mac|op|var)">$/.test(tag)) {{
        depth++;
        if (depth > 1) throw new Error(`nested span in ${{c.lang}}: ${{html}}`);
      }} else if (tag === "</span>") {{
        depth--;
        if (depth < 0) throw new Error(`extra </span> in ${{c.lang}}`);
      }} else {{
        throw new Error(`unexpected raw HTML tag ${{tag}} in ${{c.lang}}`);
      }}
      i = close + 1;
    }} else if (html[i] === ">") {{
      throw new Error(`unescaped raw > in ${{c.lang}}`);
    }} else {{
      const next = html.indexOf("<", i);
      const chunk = next < 0 ? html.slice(i) : html.slice(i, next);
      if (chunk.includes(">")) throw new Error(`unescaped > in text chunk for ${{c.lang}}`);
      plain += decodeEntities(chunk);
      i = next < 0 ? html.length : next;
    }}
  }}
  if (depth !== 0) throw new Error(`unbalanced spans in ${{c.lang}}`);
  if (plain !== c.src) {{
    throw new Error(`round-trip text mismatch for ${{c.lang}}:\nGOT: ${{JSON.stringify(plain)}}\nEXP: ${{JSON.stringify(c.src)}}`);
  }}
}}
console.log("GAP-212 NODE OK");
"#,
            highlighter = HIGHLIGHTER_JS
        );

        let script_path =
            std::env::temp_dir().join(format!("cs16_gap212_hl_{}.mjs", std::process::id()));
        fs::write(&script_path, &js_script).expect("write gap_212 node test script");
        let output = Command::new("node")
            .arg(&script_path)
            .output()
            .expect("node must be available to verify HIGHLIGHTER_JS");
        let _ = fs::remove_file(&script_path);
        assert!(
            output.status.success(),
            "Node.js HIGHLIGHTER_JS verification failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("GAP-212 NODE OK"));
    }
}
