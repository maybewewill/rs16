//! The files a map needs beside itself.

use cs_assets::bsp::{BspMap, LIGHT_LEFT_OUT, TEXTURE_NOT_FOUND};
use cs_engine::PrecacheTables;
use cs_vfs::Vfs;

use super::{Report, Severity, count};

/// The wads the map was built with, and its sky.
pub(super) fn check_map(game: &Vfs, bsp: &BspMap, report: &mut Report) {
    let sides = ["rt", "bk", "lf", "ft", "up", "dn"];
    let missing: Vec<String> = sides
        .iter()
        .map(|side| format!("gfx/env/{}{side}.tga", bsp.skyname))
        .filter(|file| {
            !game.exists(file) && !game.exists(&format!("{}.bmp", &file[..file.len() - 4]))
        })
        .collect();
    if !missing.is_empty() {
        let text = format!("The pictures of the sky \"{}\" are missing.", bsp.skyname);
        report.problem(Severity::Warning, "sky", text, missing);
    }
}

fn wads(bsp: &BspMap) -> Vec<String> {
    let world = bsp.entities.iter().find(|e| e.classname() == "worldspawn");
    let list = world.and_then(|w| w.get("wad")).unwrap_or_default();
    list.split(';')
        .filter_map(|path| path.rsplit(['/', '\\']).next())
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

/// `lines` is what the log said while the map was loaded.
pub(super) fn check_loading(lines: Vec<(String, usize)>, report: &mut Report) {
    let mut missing: Vec<String> = Vec::new();
    let mut dark: Vec<String> = Vec::new();
    let mut damaged: Vec<String> = Vec::new();
    for (line, _) in lines {
        if let Some(name) = line.strip_prefix(TEXTURE_NOT_FOUND) {
            missing.push(name.trim().trim_start_matches("texture=").to_string());
        } else if line.starts_with(LIGHT_LEFT_OUT) {
            dark.push(line);
        } else {
            damaged.push(line);
        }
    }
    if !missing.is_empty() {
        let text = format!(
            "{}: a chequered pattern shows instead.",
            count(missing.len(), "texture is missing", "textures are missing")
        );
        report.problem(Severity::Warning, "textures", text, missing);
    }
    if !dark.is_empty() {
        let text = "The map has more light in it than there is room for: some walls show without.";
        report.problem(Severity::Warning, "light", text, dark);
    }
    if !damaged.is_empty() {
        let text = "Parts of the file are damaged; they are left out.";
        report.problem(Severity::Warning, "file", text, damaged);
    }
}

/// Wads the map names and the game does not have. Only of interest when textures are missing.
pub(super) fn missing_wads(game: &Vfs, bsp: &BspMap) -> Vec<String> {
    wads(bsp)
        .into_iter()
        .filter(|wad| !game.exists(wad))
        .collect()
}

/// What the game asked for when the map started.
pub(super) fn check_precache(game: &Vfs, map: &str, tables: &PrecacheTables, report: &mut Report) {
    let map = format!("maps/{map}.bsp");
    let mut models = Vec::new();
    let mut sprites = Vec::new();
    for name in tables.model_names() {
        if name.starts_with('*') || name.eq_ignore_ascii_case(&map) || game.exists(name) {
            continue;
        }
        if name.to_ascii_lowercase().ends_with(".spr") {
            sprites.push(name.clone());
        } else {
            models.push(name.clone());
        }
    }
    let sounds: Vec<String> = tables
        .sound_names()
        .iter()
        .filter(|name| !name.starts_with('!'))
        // The mark of a sound that is read while it plays, and a path from the top.
        .filter(|name| !game.exists(&format!("sound/{}", name.trim_start_matches(['*', '/']))))
        .cloned()
        .collect();
    let other: Vec<String> = tables
        .generic_names()
        .iter()
        .filter(|name| !game.exists(name))
        .cloned()
        .collect();
    for (topic, one, many, missing) in [
        ("models", "model is", "models are", models),
        ("sprites", "sprite is", "sprites are", sprites),
        ("sounds", "sound is", "sounds are", sounds),
        ("files", "other file is", "other files are", other),
    ] {
        if !missing.is_empty() {
            let text = format!("{} missing.", count(missing.len(), one, many));
            report.problem(Severity::Warning, topic, text, missing);
        }
    }
}
