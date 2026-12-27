//! The page of the permissions: what each allows, and the functions that ask for it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cs_mod_api::Permission;

use super::page::{self, Page, escape};
use super::reference::Reference;

/// What a plugin may do with it. A new permission has to be described here to compile.
pub fn about(permission: Permission) -> &'static str {
    match permission {
        Permission::Entities => {
            "Change players and the world: health, money, places, weapons, entities, zones, props and game modes."
        }
        Permission::Messages => {
            "Write to players: chat, texts on the screen, windows, and effects on the whole screen."
        }
        Permission::Cvars => "Make console variables, and read and set those of the server.",
        Permission::Commands => {
            "Run commands of the server console, change the map, kick players and find the target of a command."
        }
        Permission::Menus => "Show menus and close them.",
        Permission::Timers => "Run functions later.",
        Permission::Traces => "Ask what is on a line or at a place of the map.",
        Permission::Sound => "Play sounds.",
        Permission::Storage => "Keep values over maps and restarts.",
        Permission::Hud => {
            "Draw on the screen. Only for the part of a plugin that runs in our own client."
        }
        Permission::Input => {
            "Read the keys. Only for the part of a plugin that runs in our own client."
        }
        Permission::NetCustom => {
            "Send messages of your own to the part of the plugin that runs in our own client."
        }
        Permission::Vfx => "Show beams, sparks, explosions and lights.",
        Permission::Weapons => "Make weapons of your own and send bullets elsewhere.",
        Permission::Admins => "Change the list of the admins.",
        Permission::Rpc => "Offer functions to other plugins, call theirs, and send events.",
        Permission::Http => {
            "Send data to a web address. The host is named with it: http:example.com."
        }
        Permission::ClientCmd => {
            "Run commands on the computer of a player, or on the server in a player's name."
        }
        Permission::Files => "Read and write files in the folder of the plugin.",
        Permission::RawMessages => {
            "Send any message of the game value by value, and change those of the game."
        }
        Permission::GameFiles => {
            "Read the files of the game: maps, lists and sprites, but no settings."
        }
    }
}

pub fn page(reference: &Reference) -> Page {
    let mut needed: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for topic in &reference.topics {
        for entry in topic.entries.iter().map(|i| &reference.entries[*i]) {
            for name in entry.permission.iter().flat_map(|p| p.split(" or ")) {
                let place = &reference.places[&entry.key];
                needed.entry(name).or_default().push((&entry.title, place));
            }
        }
    }
    let mut main = String::from(
        "<h1>Permissions</h1>\n<p>A plugin names what it wants to do, and the server lets it do \
         only that. Name them in <code>mod.info</code>:</p>\n",
    );
    main.push_str(&page::code_block(
        "py",
        "mod.info(id=\"my_plugin\", version=\"1.0.0\", permissions=[\"entities\", \"messages\"])",
    ));
    main.push_str(
        "<p>A plugin in Rust, C++ or Go names them in its <code>mod.toml</code>. A call without \
         its permission is a <code>PermissionError</code> in Python and an error in the other \
         languages. Reading what a player has needs no permission.</p>\n",
    );
    let mut heads = Vec::new();
    for permission in Permission::ALL_VARIANTS {
        let name = permission.as_str();
        heads.push((name.to_string(), name.to_string(), false));
        let _ = write!(
            main,
            "<h2 id=\"{name}\"><code>{name}</code></h2>\n<p>{}</p>\n",
            escape(about(permission))
        );
        if let Some(functions) = needed.get(name) {
            let links = functions.iter().map(|(title, place)| {
                format!("<a href=\"{place}\"><code>{}</code></a>", escape(title))
            });
            let links: Vec<_> = links.collect();
            let _ = writeln!(main, "<p>Asked for by {}.</p>", links.join(", "));
        }
    }
    Page {
        path: "permissions.html".into(),
        title: "Permissions of a plugin".into(),
        about:
            "What each permission of a ReStrike plugin allows, and the functions that ask for it."
                .into(),
        side: String::new(),
        main,
        toc: page::toc(&heads),
    }
}
