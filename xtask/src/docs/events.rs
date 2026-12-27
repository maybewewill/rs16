//! The page of the events: every hook with its fields, from the docstrings of `HookId` and `Event`
//! and from `docs/api/hooks.toml`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use cs_mod_api::{HookId, HookPhase};
use serde::Deserialize;

use super::docstring::first_sentence;
use super::entries::Entry;
use super::page::{self, Page, code_block, escape};
use super::reference::{Reference, page_id};

/// What `hooks.toml` says about a hook.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    /// `damage=f0`: the name in Python, and where the other languages find it.
    fields: Vec<String>,
    /// The fields that a plugin may set.
    #[serde(default)]
    pub change: Vec<String>,
    #[serde(default)]
    pub returns: String,
    /// Fields that the stub does not name: type and text.
    #[serde(default)]
    own: BTreeMap<String, (String, String)>,
    pub example: String,
}

pub struct Events {
    pub hooks: BTreeMap<String, Hook>,
}

/// A field of a hook.
pub struct Field<'a> {
    pub name: &'a str,
    /// `i0`, `f0`, `s0` or nothing.
    pub other: &'a str,
    pub ty: String,
    pub text: String,
    pub change: bool,
}

impl Events {
    pub fn read(root: &Path) -> Result<Self, String> {
        let text = super::read_text(&root.join("docs/api/hooks.toml"))?;
        let hooks = toml::from_str(&text).map_err(|e| format!("hooks.toml: {e}"))?;
        Ok(Self { hooks })
    }

    pub fn fields<'a>(&'a self, name: &str, reference: &Reference) -> Vec<Field<'a>> {
        let Some(hook) = self.hooks.get(name) else {
            return Vec::new();
        };
        let read = |field: &'a String| {
            let (name, other) = field.split_once('=').unwrap_or((field, ""));
            let (ty, text) = match (hook.own.get(name), reference.of(&format!("Event.{name}"))) {
                (Some((ty, text)), _) => (ty.clone(), text.clone()),
                (_, Some(entry)) => (entry.ty.clone(), about(entry)),
                _ => Default::default(),
            };
            let change = hook.change.iter().any(|c| c == name);
            Field {
                name,
                other,
                ty,
                text,
                change,
            }
        };
        hook.fields.iter().map(read).collect()
    }

    pub fn page(&self, reference: &Reference) -> Page {
        let mut main = String::from(INTRO);
        let mut heads = Vec::new();
        let mut lists = String::new();
        let mut sections = String::new();
        for (title, hooks) in GROUPS {
            let id = page_id(title);
            heads.push((id.clone(), title.to_string(), true));
            let _ = write!(lists, "<h3>{title}</h3>\n<table><tbody>\n");
            let _ = writeln!(sections, "<h2 id=\"{id}\">{title}</h2>");
            for name in *hooks {
                let key = format!("HookId.{}", name.to_ascii_uppercase());
                let Some(hook) = reference.of(&key) else {
                    continue;
                };
                heads.push((name.to_string(), name.to_string(), false));
                let _ = writeln!(
                    lists,
                    "<tr><td><a href=\"#{name}\"><code>{name}</code></a></td><td>{}</td></tr>",
                    reference.line(hook.doc.first_sentence(), "", name)
                );
                sections.push_str(&self.section(hook, name, reference));
            }
            lists.push_str("</tbody></table>\n");
        }
        main.push_str(&lists);
        main.push_str(&sections);
        Page {
            path: "events.html".into(),
            title: "Events: all hooks for plugins".into(),
            about: "Every event of the game that a ReStrike plugin can hook: when it comes, its \
                    fields, what can be changed, an example, and the name in AMX Mod X."
                .into(),
            side: String::new(),
            main,
            toc: page::toc(&heads),
        }
    }

    fn section(&self, entry: &Entry, name: &str, reference: &Reference) -> String {
        let line = |text: &str| reference.line(text, "", name);
        let mut out = format!(
            "<section class=\"fn\" id=\"{name}\"><h3><a href=\"#{name}\">{name}</a></h3>\n"
        );
        for text in &entry.doc.text {
            let _ = writeln!(out, "<p>{}</p>", line(text));
        }
        let fields = self.fields(name, reference);
        if fields.is_empty() {
            out.push_str("<p>The event has no fields of its own.</p>\n");
        } else {
            out.push_str(
                "<table><thead><tr><th>Field</th><th>Type</th><th>What it holds</th>\
                 <th>Rust, C++, Go</th></tr></thead><tbody>\n",
            );
            for field in &fields {
                let code = format!("<code>ev.{}</code>", field.name);
                let place = reference.places.get(&format!("Event.{}", field.name));
                let code = match place {
                    Some(place) => format!("<a href=\"{place}\">{code}</a>"),
                    None => code,
                };
                let change = if field.change {
                    " <b>Can be changed.</b>"
                } else {
                    ""
                };
                let _ = writeln!(
                    out,
                    "<tr><td>{code}</td><td class=\"type\">{}</td><td>{}{change}</td><td>{}</td></tr>",
                    escape(&field.ty),
                    line(&field.text),
                    other_languages(field.other),
                );
            }
            out.push_str("</tbody></table>\n");
        }
        let hook = self.hooks.get(name);
        let returns = hook.map_or("", |h| h.returns.as_str());
        let only_after = HookId::ALL
            .iter()
            .find(|h| h.as_name() == name)
            .is_some_and(|h| !h.is_called(HookPhase::Pre));
        let returns = if only_after {
            "The return value does nothing: the event is told when it has happened."
        } else {
            returns
        };
        if !returns.is_empty() {
            let _ = writeln!(out, "<p class=\"note\">{}</p>", line(returns));
        }
        for note in &entry.doc.notes {
            let _ = writeln!(out, "<p class=\"note\">{}</p>", line(note));
        }
        if let Some(hook) = hook {
            out.push_str(&code_block("py", hook.example.trim()));
        }
        if !entry.doc.amxx.is_empty() {
            let names = entry.doc.amxx.iter();
            let names: Vec<_> = names
                .map(|n| format!("<code>{}</code>", escape(n)))
                .collect();
            let _ = writeln!(out, "<p class=\"amxx\">AMX Mod X: {}</p>", names.join(", "));
        }
        out.push_str("</section>\n");
        out
    }
}

/// `i0` is the first number: `hook_arg_i32(0)`, in Go `HookInt(0)`.
fn other_languages(place: &str) -> String {
    let (kind, number) = place.split_at(place.len().min(1));
    match kind {
        "i" => format!("<code>i32 {number}</code>"),
        "f" => format!("<code>f32 {number}</code>"),
        "s" => format!("<code>str {number}</code>"),
        _ => String::new(),
    }
}

/// The text of a field without the sentences that say in which hooks it is: here that is known.
fn about(entry: &Entry) -> String {
    let mut kept = Vec::new();
    for text in &entry.doc.text {
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let sentence = first_sentence(rest);
            rest = rest[sentence.len()..].trim_start();
            let known = [
                "Filled in ",
                "Changing it has no effect",
                "Can be changed",
                "Can be set",
            ];
            if !known.iter().any(|start| sentence.starts_with(start)) {
                kept.push(sentence);
            }
        }
    }
    kept.join(" ")
}

const INTRO: &str = r#"<h1>Events</h1>
<p>A plugin hooks an event, and its function runs each time the event comes. The function gets one object, <code>ev</code>, with the fields listed at each event.</p>
<pre class="code" data-lang="py"><span class="d">@mod.hook</span>(<span class="s">"player_take_damage"</span>, phase=<span class="s">"pre"</span>)
<span class="k">def</span> <span class="d">hurt</span>(ev):
    <span class="k">if</span> ev.attacker <span class="k">is</span> <span class="k">None</span>:
        <span class="k">return</span> HookAction.SUPERCEDE   <span class="c"># stop it</span>
    ev.damage = ev.damage / <span class="n">2</span>         <span class="c"># or change it</span></pre>
<ul>
<li>The phase <code>"pre"</code> comes before the game acts and can stop or change it. <code>"post"</code> comes after it.</li>
<li><a href="api/hooks.html#hookaction"><code>HookAction.SUPERCEDE</code></a> stops what the game was about to do and the hooks of other plugins after yours. Setting a field that can be changed counts by itself, without a return value. A field that cannot be changed raises an error.</li>
<li>With <code>only=["weaponbox"]</code> the server calls your function only for these classes, messages or sounds. Use it for events that come often.</li>
<li>The last column says where Rust, C++ and Go find the value: <code>i32 0</code> is <code>hook_arg_i32(0)</code>, <code>f32 0</code> is <code>hook_arg_f32(0)</code> and <code>str 0</code> is <code>hook_arg_str(0)</code>. In Go they are <code>HookInt(0)</code>, <code>HookFloat(0)</code> and <code>HookText(0)</code>.</li>
</ul>
"#;

/// The hooks in the order of the page.
pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "Players in the game",
        &[
            "player_spawn",
            "player_respawn",
            "spawn_point",
            "player_take_damage",
            "player_trace_attack",
            "player_killed",
            "player_death",
            "player_blind",
            "team_change",
            "player_jump",
            "player_duck",
            "player_reset_max_speed",
            "players_should_collide",
            "player_pre_think",
            "player_post_think",
            "run_usercmd",
            "post_usercmd",
        ],
    ),
    (
        "Joining, chat, commands and menus",
        &[
            "client_connect",
            "client_put_in_server",
            "client_authorized",
            "client_disconnect",
            "client_userinfo_changed",
            "client_cvar_value",
            "player_say",
            "client_command",
            "menu_select",
        ],
    ),
    (
        "Weapons and buying",
        &[
            "buy_attempt",
            "can_buy_item",
            "can_have_player_item",
            "weapon_deploy",
            "weapon_primary_attack",
            "weapon_secondary_attack",
            "weapon_reload",
            "weapon_idle",
            "weapon_holster",
            "weapon_animation",
            "weapon_box_dropped",
            "grenade_throw",
            "bullet",
        ],
    ),
    (
        "Round, bomb and hostages",
        &[
            "round_start",
            "freeze_time_end",
            "round_end_check",
            "round_end",
            "bomb_planting",
            "bomb_planted",
            "bomb_defusing",
            "bomb_defused",
            "bomb_exploded",
            "hostage_touched",
            "hostage_rescued",
        ],
    ),
    (
        "Entities",
        &[
            "map_key_values",
            "spawn_entity",
            "think",
            "touch",
            "blocked",
            "entity_use",
            "entity_take_damage",
            "entity_sound",
            "set_model",
        ],
    ),
    (
        "Server and map",
        &[
            "server_activate",
            "server_deactivate",
            "start_frame",
            "server_command",
            "cvar_changed",
            "log_event",
            "rewound",
        ],
    ),
    (
        "What clients are told",
        &[
            "user_message",
            "add_to_full_pack",
            "update_client_data",
            "get_weapon_data",
        ],
    ),
    (
        "What plugins do",
        &[
            "eng_create_entity",
            "eng_remove_entity",
            "eng_emit_sound",
            "eng_send_usermsg",
            "eng_client_print",
            "eng_center_print",
            "eng_kick",
            "eng_change_level",
        ],
    ),
];
