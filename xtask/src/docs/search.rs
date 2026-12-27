//! `search.json`: `[name, what it is, page below docs/]`.

use super::amxx::{Name, title};
use super::cvars::Row;
use super::guides::Guides;
use super::page::Page;
use super::reference::{Reference, hook_name, plain};
use super::topics::is_hook;

pub type Found = (String, String, String);

pub fn list(
    reference: &Reference,
    pages: &[Page],
    guides: &Guides,
    names: &[Name],
    console: &[Row],
) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for entry in &reference.entries {
        let (name, what) = if is_hook(entry) {
            (hook_name(entry), "Event. ")
        } else {
            (entry.title.clone(), "")
        };
        let Some(place) = reference.places.get(&entry.key) else {
            continue;
        };
        let text = plain(entry.doc.first_sentence());
        all.push((name, format!("{what}{text}"), place.clone()));
    }
    for page in pages {
        all.push((page.title.clone(), "Page".into(), page.path.clone()));
    }
    for (page, head) in &guides.heads {
        if head.level > 1 {
            let title = pages.iter().find(|p| p.path == *page);
            let title = title.map_or("", |p| &p.title);
            let to = format!("{page}#{}", head.id);
            all.push((head.text.clone(), format!("Guide: {title}"), to));
        }
    }
    for row in console {
        let kind = match row.value {
            Some(_) => "Console variable. ",
            None => "Console command. ",
        };
        let to = format!("cvars.html#{}", row.name);
        all.push((row.name.clone(), format!("{kind}{}", row.about), to));
    }
    for name in names {
        let entry = name.key.as_ref().and_then(|key| reference.of(key));
        let (here, to) = match entry {
            Some(entry) => (title(entry), reference.places[&entry.key].clone()),
            None => (
                name.with_us.replace('`', ""),
                format!("amxx.html#{}", name.name),
            ),
        };
        let what = format!("AMX Mod X, {}: {here}", name.include);
        all.push((name.name.clone(), what, to));
    }
    // Constants and the like, which the include files do not list as functions.
    let listed: std::collections::BTreeSet<&str> = names.iter().map(|n| n.name.as_str()).collect();
    for entry in &reference.entries {
        let Some(place) = reference.places.get(&entry.key) else {
            continue;
        };
        let others = entry
            .doc
            .amxx
            .iter()
            .filter(|n| !listed.contains(n.as_str()));
        for name in others {
            all.push((
                name.clone(),
                format!("AMX Mod X: {}", title(entry)),
                place.clone(),
            ));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|(name, _, to)| seen.insert((name.clone(), to.clone())));
    all
}
