//! Puts the parts of the web folder together: the game page also at `play/`, and for the public
//! website the landing page on top.

use std::fs;
use std::path::Path;

/// Folders of `web/` that belong to the public website only and stay out of a server's web folder.
pub const SITE_ONLY_DIRS: [&str; 2] = ["landing", "media"];

/// The film of the landing page. It is too large for the repository, so the website build fetches it.
pub const FILM: &str = "media/film.mp4";

fn io_err(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// The game page for `play/`: the same page, with all its addresses seen from the folder above.
pub fn play_page(index: &str) -> Result<String, String> {
    if index.contains("<base ") || index.contains("href=\"#") {
        return Err("web/index.html must not use <base> or links to #places".into());
    }
    let head = "<head>";
    let at = index.find(head).ok_or("web/index.html has no <head>")? + head.len();
    let mut page = index.to_owned();
    page.insert_str(at, "\n  <base href=\"../\">");
    Ok(page)
}

/// Writes `play/index.html` and the shared style. With `landing` the landing page takes the place
/// of the game page at the top, together with its pictures and films.
pub fn stage_site(web: &Path, out: &Path, landing: bool) -> Result<(), String> {
    let read = |p: &Path| fs::read_to_string(p).map_err(|e| io_err(p, &e));
    let play = out.join("play");
    fs::create_dir_all(&play).map_err(|e| io_err(&play, &e))?;
    let page = play_page(&read(&web.join("index.html"))?)?;
    fs::write(play.join("index.html"), page).map_err(|e| io_err(&play, &e))?;
    let copy =
        |from: &Path, to: &Path| fs::copy(from, to).map(|_| ()).map_err(|e| io_err(from, &e));
    copy(&web.join("site.css"), &out.join("site.css"))?;
    if !landing {
        return Ok(());
    }
    for file in ["index.html", "landing.js"] {
        copy(&web.join("landing").join(file), &out.join(file))?;
    }
    let (from, to) = (web.join("media"), out.join("media"));
    fs::create_dir_all(&to).map_err(|e| io_err(&to, &e))?;
    for entry in fs::read_dir(&from).map_err(|e| io_err(&from, &e))? {
        let entry = entry.map_err(|e| io_err(&from, &e))?;
        copy(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}
