//! The first page of the docs: from nothing to a plugin that runs, then all topics.

use std::fmt::Write as _;

use super::entries::Sort;
use super::page::{self, GITHUB, Page, code_block, escape};
use super::reference::Reference;

/// The plugin of the page. A test lets the Python of the server read it.
pub const PLUGIN: &str = r#"from cs16 import mod, Color

mod.info(id="hello", version="1.0.0", permissions=["entities", "messages"])


@mod.hook("player_spawn", phase="post")
def spawned(ev):
    ev.player.chat(f"Hello {ev.player.name}, write /armor in the chat")


@mod.chat_command("/armor")
def armor(player, args):
    if not player.alive:
        player.chat("You are dead")
        return
    player.armor = 100
    player.chat(f"{Color.GREEN}Your armor is 100")


def test_armor(t):
    ann = t.player("Ann")
    t.say(ann, "/armor")
    t.expect(ann, "Your armor is 100")
    assert ann.armor == 100"#;

pub fn page(reference: &Reference) -> Page {
    let mut main = format!(
        r#"<h1>Your first plugin</h1>
<p>A plugin changes what happens on a server: commands, menus, rules, weapons, whole game modes. This one takes five minutes. You need no Steam and no other program for the first three steps.</p>
<p class="note">You do not write code? <a href="ai.html">Let an AI write it</a>.</p>
<h2 id="get">1. Get the server</h2>
<p>Download ReStrike for Windows, Linux or macOS from the <a href="{GITHUB}/releases">release page</a> and unpack it. The program <code>cs-server</code> in it is the server. Open a terminal in that folder. On Windows write <code>.\cs-server.exe</code> where <code>cs-server</code> stands below, on Linux and macOS <code>./cs-server</code>.</p>
<h2 id="write">2. Write the plugin</h2>
<p>Make a folder <code>my_plugins</code>, and in it the file <code>hello.py</code>:</p>
"#
    );
    main.push_str(&code_block("python", PLUGIN));
    main.push_str(
        r#"<p>It greets everybody who spawns, and gives armor to who writes <code>/armor</code>. The <a href="permissions.html">permissions</a> say what a plugin may do. The last function is a test.</p>
<h2 id="test">3. Test it</h2>
"#,
    );
    main.push_str(&code_block(
        "bash",
        "cs-server --test-plugin my_plugins/hello.py",
    ));
    main.push_str(
        r#"<p>The server makes an empty room, lets a player join and runs every function whose name begins with <code>test_</code>. It says which passed, and for one that failed the line and what the player saw. <a href="api/tests.html">All a test can do</a>.</p>
<h2 id="play">4. Play with it</h2>
<p>Now the server needs the files of the game. It finds those of Steam by itself; for others add <code>--gamedir</code> with the folder of Half-Life.</p>
"#,
    );
    main.push_str(&code_block(
        "bash",
        "cs-server --map de_dust2 --mods-dir my_plugins",
    ));
    main.push_str(
        r#"<p>Join with <code>connect 127.0.0.1</code> in the console of the game, with ReStrike or with the original. Then change the file and save it: with <code>sv_mod_autoreload 1</code> the server loads it anew at once. <code>mod_list</code> in its console shows what is loaded, <code>mod_reload hello</code> loads one plugin again. Errors stand there, too.</p>
<h2 id="more">Go on from here</h2>
<ul>
<li><a href="events.html">Events</a>: everything that a plugin can hear of, change and stop.</li>
<li><a href="guide/features.html">Classes for whole features</a>: a shop, zones, classes of players, game modes and weapons of your own in a few lines.</li>
<li><a href="guide/tools.html">Tests and tools</a>: Python on the console of a running server, and plugins to start from.</li>
<li><a href="guide/rust.html">Rust</a>, <a href="guide/cpp-go.html">C++ and Go</a>: the same functions, compiled.</li>
<li><a href="amxx.html">From AMX Mod X</a>: find the function for each native, or run your <code>.amxx</code> files as they are.</li>
<li><a href="../mods/">Plugins</a> to read and to download, and a <a href="../playground/">playground</a> in the browser.</li>
</ul>
<h2 id="topics">All functions by topic</h2>
"#,
    );
    let mut group = "";
    for topic in &reference.topics {
        if topic.group != group {
            if !group.is_empty() {
                main.push_str("</tbody></table>\n");
            }
            group = &topic.group;
            let _ = write!(main, "<h3>{}</h3>\n<table><tbody>\n", escape(group));
        }
        let entries = topic.entries.iter().map(|i| &reference.entries[*i]);
        let functions = entries.filter(|e| e.sort == Sort::Function).count();
        let many = match functions {
            0 => String::new(),
            1 => "1 function".into(),
            n => format!("{n} functions"),
        };
        let _ = writeln!(
            main,
            "<tr><td><a href=\"api/{}.html\">{}</a></td><td>{}</td><td>{many}</td></tr>",
            topic.id,
            escape(&topic.title),
            reference.line(super::docstring::first_sentence(&topic.intro), "", ""),
        );
    }
    main.push_str("</tbody></table>\n");
    let heads = [
        ("get", "1. Get the server"),
        ("write", "2. Write the plugin"),
        ("test", "3. Test it"),
        ("play", "4. Play with it"),
        ("more", "Go on from here"),
        ("topics", "All functions by topic"),
    ];
    let heads = heads.map(|(id, text)| (id.to_string(), text.to_string(), true));
    Page {
        path: "index.html".into(),
        title: "Write a plugin for Counter-Strike 1.6".into(),
        about:
            "Write, test and run your first ReStrike plugin in five minutes, then look up every \
                function, event and console variable."
                .into(),
        side: String::new(),
        main,
        toc: page::toc(&heads),
    }
}
