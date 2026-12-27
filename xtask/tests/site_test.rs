//! The parts of the website as visitors get them.

use std::fs;
use std::path::{Path, PathBuf};
use xtask::site::{FILM, SITE_ONLY_DIRS, play_page, stage_site};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn staged(landing: bool) -> PathBuf {
    let out = std::env::temp_dir().join(format!("rs16_site_{landing}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    let web = root().join("web");
    fs::copy(web.join("index.html"), out.join("index.html")).unwrap();
    stage_site(&web, &out, landing).unwrap();
    xtask::mods_hub_gen::copy_web_subdirs(&web, &out).unwrap();
    out
}

/// All values of `src`, `href`, `srcset`, `poster` and the clips named by `data-clip`.
fn addresses(page: &str) -> Vec<String> {
    let mut found = Vec::new();
    for key in ["src=\"", "href=\"", "srcset=\"", "poster=\"", "data-src=\""] {
        for part in page.split(key).skip(1) {
            if let Some(value) = part.split('"').next() {
                found.push(value.to_owned());
            }
        }
    }
    found
}

#[test]
fn a_server_keeps_the_game_first_and_gets_no_films() {
    let out = staged(false);
    let first = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(first.contains("cs16-canvas"));
    let play = fs::read_to_string(out.join("play/index.html")).unwrap();
    assert!(play.contains("cs16-canvas") && play.contains("<base href=\"../\">"));
    assert!(out.join("site.css").is_file());
    for dir in SITE_ONLY_DIRS {
        assert!(!out.join(dir).exists(), "{dir} belongs to the website only");
    }
    let _ = fs::remove_dir_all(&out);
}

#[test]
fn the_website_starts_with_the_landing_page_and_all_its_files_exist() {
    let out = staged(true);
    let page = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(!page.contains("cs16-canvas"));
    for address in addresses(&page) {
        let made_later = ["docs/", "mods/", "playground/", "icons/", "favicon"];
        if address.contains("://")
            || address.starts_with('#')
            || address == FILM
            || made_later.iter().any(|p| address.starts_with(p))
        {
            continue;
        }
        let file = out.join(address.trim_end_matches('/'));
        assert!(
            file.exists(),
            "the landing page names {address}, which is not there"
        );
    }
    // The console answers with clips that only the script names.
    let script = fs::read_to_string(out.join("landing.js")).unwrap();
    let mut clips = 0;
    for file in fs::read_dir(out.join("media")).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_some_and(|e| e == "mp4") {
            assert!(
                file.with_extension("jpg").is_file(),
                "{file:?} has no picture"
            );
            let name = file.file_stem().unwrap().to_str().unwrap().to_owned();
            assert!(
                script.contains(&format!("'{name}'")) || page.contains(&format!("{name}.mp4")),
                "nothing shows {name}"
            );
            clips += 1;
        }
    }
    assert!(clips >= 10, "{clips} clips");
    let _ = fs::remove_dir_all(&out);
}

#[test]
fn the_download_links_are_those_of_this_version() {
    let page = fs::read_to_string(root().join("web/landing/index.html")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let links: Vec<_> = addresses(&page)
        .into_iter()
        .filter(|a| a.contains("/releases/download/") && !a.ends_with(".mp4"))
        .collect();
    assert!(links.len() >= 3, "{links:?}");
    for link in links {
        assert!(
            link.contains(&format!("/v{version}/rs16-v{version}-")),
            "{link}"
        );
    }
}

#[test]
fn a_page_with_its_own_base_is_refused() {
    assert!(play_page("<head><base href=\"/\"></head>").is_err());
    assert!(play_page("<head></head><a href=\"#x\">x</a>").is_err());
    assert!(play_page("no head").is_err());
}
