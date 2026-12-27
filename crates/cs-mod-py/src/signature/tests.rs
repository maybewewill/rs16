//! The functions of `cs16` against `sdk/python/cs16.pyi`, which is all that the author of a plugin
//! sees of them: every parameter there can be given by its place and by its name.

use std::collections::{BTreeMap, BTreeSet};

use cs_mod_api::services::SharedPlatformServices;
use cs_mod_api::{DEFAULT_FUEL_PER_FRAME, DEFAULT_MEMORY_BYTES, HookId, HookPhase, Permissions};
use cs_mod_host::natives::{ActiveEvent, ClientSnap, EngineSnapshot, EntitySnap};
use cs_mod_host::runtime::{ModExecContext, ModInstance};

use super::*;
use crate::live;
use crate::runtime::PyModInstance;

/// What a function of the stub takes, written as [`Params`].
type Taken = Vec<String>;

/// Names of older versions, which still work and are not in the stub.
const OLDER: &[&str] = &[
    "Mod.subscribe_event",
    "Mod.say_all",
    "Mod.register_sound",
    "Mod.after",
    "Mod.repeat",
    "Storage.remove",
    "Storage.pop",
    "Player.get_bpammo",
    "Player.say",
    "Player.console",
];

/// Parameters that these functions take and an older stub does not name.
const MORE: &[(&str, &[&str])] = &[
    // The name of the plugin may also stand first without `id=`.
    ("Mod.info", &["*"]),
    ("Mod.chat_command", &["commands?"]),
    ("Mod.all_players", &["*", "alive_only?", "team?"]),
    ("Mod.menu", &["items?"]),
];

fn stub() -> String {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/python/cs16.pyi");
    let text = std::fs::read_to_string(file).expect("the stub");
    text.replace("\r\n", "\n")
}

/// Splits at the commas that are in no bracket and in no text.
fn parts(list: &str) -> Vec<&str> {
    let (mut deep, mut quote, mut start) = (0, None, 0);
    let mut all = Vec::new();
    for (at, c) in list.char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => deep += 1,
            (None, ')' | ']' | '}') => deep -= 1,
            (None, ',') if deep == 0 => {
                all.push(&list[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    all.push(&list[start..]);
    let all = all.into_iter().map(str::trim);
    all.filter(|part| !part.is_empty()).collect()
}

/// `name: Type = default` as `name?`.
fn param(part: &str) -> String {
    let end = part.find([':', '=', ' ']).unwrap_or(part.len());
    let has_default = part[end..].contains('=') && !part.starts_with('*');
    format!("{}{}", &part[..end], if has_default { "?" } else { "" })
}

/// The text between a bracket at the start of `text` and the one that closes it.
fn inside(text: &str) -> &str {
    let (mut deep, mut quote) = (0, None);
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => deep += 1,
            (None, ')' | ']' | '}') => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return &text[1..at];
        }
    }
    let start: String = text.chars().take(80).collect();
    panic!("no closing bracket: {start}");
}

/// Every method of every class of the stub, `Player.set_health`, with what it takes. `Player`
/// alone makes one. What a class has from others is its own.
fn functions(stub: &str) -> BTreeMap<String, Taken> {
    let mut classes: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut found: Vec<(&str, &str, Taken)> = Vec::new();
    let mut marks: Vec<&str> = Vec::new();
    let mut at = 0;
    for line in stub.split_inclusive('\n') {
        let here = at;
        at += line.len();
        if let Some(rest) = line.strip_prefix("class ") {
            let end = rest.find(['(', ':']).expect("the end of a name");
            let bases = match rest[end..].starts_with('(') {
                true => parts(inside(&stub[here + "class ".len() + end..])),
                false => Vec::new(),
            };
            classes.push((&rest[..end], bases));
        } else if !line.starts_with([' ', '\n', '#', ')']) {
            assert!(!line.starts_with("def "), "a function in no class: {line}");
            marks.clear();
        }
        let Some(rest) = line.strip_prefix("    ") else {
            continue;
        };
        if rest.starts_with('@') {
            marks.push(rest.trim());
        } else if let Some(rest) = rest.strip_prefix("def ") {
            let marks = std::mem::take(&mut marks);
            let name = &rest[..rest.find('(').expect("a bracket")];
            let of_language = name.starts_with("__") && name != "__init__";
            let no_method = |mark: &&str| {
                mark.contains("property") || mark.contains(".setter") || mark.contains("overload")
            };
            if of_language || marks.iter().any(no_method) {
                continue;
            }
            let open = here + line.find('(').expect("a bracket");
            let taken = parts(inside(&stub[open..]));
            let taken = taken.into_iter().filter(|p| *p != "self").map(param);
            let class = classes.last().expect("a class").0;
            found.push((class, name, taken.collect()));
        }
    }
    let mut all = BTreeMap::new();
    for (class, bases) in &classes {
        let of = |c: &str| c == *class || bases.contains(&c);
        for (_, name, taken) in found.iter().filter(|(c, ..)| of(c)) {
            let full = match *name {
                "__init__" => (*class).to_string(),
                name => format!("{class}.{name}"),
            };
            all.insert(full, taken.clone());
        }
    }
    // The mixins, whose methods are those of `Player` and `Mod`.
    all.retain(|name, _| !name.starts_with('_'));
    all
}

/// The same from the tables.
fn tables() -> BTreeMap<String, Params> {
    let mut all = BTreeMap::new();
    let mut add = |class: &str, rows: Vec<(&'static str, Params)>| {
        for (name, params) in rows {
            let old = all.insert(format!("{class}.{name}"), params);
            assert!(old.is_none(), "{class}.{name} is there twice");
        }
    };
    for (class, table) in [
        ("Mod", MOD),
        ("Player", PLAYER),
        ("Entity", ENTITY),
        ("Vfx", VFX),
        ("Storage", STORAGE),
        ("Leaderboard", LEADERBOARD),
        ("Menu", MENU),
        ("Cvar", live::cvars::METHODS),
        ("CustomWeapon", live::custom::METHODS),
    ] {
        add(class, table.to_vec());
    }
    let mut made = vec![
        ("Player", PLAYER_NEW),
        ("Menu", MENU_NEW),
        ("CustomWeapon", CUSTOM_WEAPON_NEW),
    ];
    for (class, new, rows) in live::signatures() {
        add(class, rows);
        made.extend(new.map(|params| (class, params)));
    }
    for (class, params) in made {
        all.insert(class.to_string(), params);
    }
    all
}

/// A parameter as the stub would have it.
fn as_in_stub(param: &str) -> String {
    let optional = param.contains('?') && !param.starts_with('*');
    let name = param.split(['?', '|']).next().unwrap_or(param);
    format!("{name}{}", if optional { "?" } else { "" })
}

#[test]
fn every_function_takes_what_the_stub_says() {
    let (text, tables) = (stub(), tables());
    let stub = functions(&text);
    assert!(stub.len() > 300, "only {} functions read", stub.len());
    let more: BTreeMap<_, _> = MORE.iter().copied().collect();
    let mut wrong = Vec::new();
    for (name, taken) in &stub {
        let Some(params) = tables.get(name) else {
            wrong.push(format!("{name}: only in the stub"));
            continue;
        };
        let more = more.get(name.as_str()).copied().unwrap_or(&[]);
        let known = |p: &String| !more.contains(&p.as_str());
        // The function of a decorator that may also be given at once.
        let params = params.iter().filter(|p| !p.contains('@'));
        let params: Taken = params.map(|p| as_in_stub(p)).filter(known).collect();
        let taken: Taken = taken.iter().filter(|p| known(p)).cloned().collect();
        if params != taken {
            wrong.push(format!("{name}: {params:?}, in the stub {taken:?}"));
        }
    }
    for (name, params) in tables.iter().filter(|(name, _)| !stub.contains_key(*name)) {
        // The stub says nothing of `Scheduler()`, which takes nothing.
        let bare = params.is_empty() && text.contains(&format!("\nclass {name}:"));
        if !bare && !OLDER.contains(&name.as_str()) {
            wrong.push(format!("{name}: not in the stub"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The parameters of the stub that have names, and how many of them can be given by place.
fn named(taken: &Taken) -> (Vec<(&str, bool)>, usize) {
    let mut places = None;
    let mut all = Vec::new();
    for param in taken {
        match param.as_str() {
            "/" => {}
            p if p.starts_with("**") => {}
            p if p.starts_with('*') => places = Some(all.len()),
            p => all.push((p.trim_end_matches('?'), p.ends_with('?'))),
        }
    }
    let places = places.unwrap_or(all.len());
    (all, places)
}

#[test]
fn every_argument_finds_its_parameter_by_place_and_by_name() {
    let vm = PyVm::new("t", "t.py", DEFAULT_MEMORY_BYTES).unwrap();
    let tables = tables();
    let value = |at: usize| PyVal::Int(at as i64 + 100);
    for (name, taken) in functions(&stub()) {
        let params = tables[&name];
        let (all, places) = named(&taken);
        let call = |args: Vec<PyVal>, kwargs: BTreeMap<String, PyVal>| {
            let args = bind(&vm, &name, params, args, kwargs)?;
            let given = all.iter().map(|(p, _)| args.given(p)?.as_int());
            Ok::<Vec<Option<i64>>, PyError>(given.collect())
        };
        let refused = |args: Vec<PyVal>, kwargs: BTreeMap<String, PyVal>, why: &str| {
            let error = bind(&vm, &name, params, args, kwargs).expect_err(&name);
            assert_eq!(error.exception_kind(), "TypeError", "{name}: {error:?}");
            assert!(error.message_text().contains(why), "{name}: {error:?}");
        };
        let by_name = |from: usize| -> BTreeMap<String, PyVal> {
            let names = all.iter().enumerate().skip(from);
            names
                .map(|(at, (p, _))| (p.to_string(), value(at)))
                .collect()
        };
        let by_place = |n: usize| -> Vec<PyVal> { (0..n).map(value).collect() };
        let wanted: Vec<_> = (0..all.len()).map(|at| value(at).as_int()).collect();
        // Only `PlayerData(name, /)` has a parameter without a name.
        let nameless = taken.iter().position(|p| p == "/").unwrap_or(0);
        for from in nameless..=places {
            let got = call(by_place(from), by_name(from)).unwrap();
            assert_eq!(got, wanted, "{name}, {from} by place");
        }

        if let Some((first, _)) = all.first()
            && places > 0
            && nameless == 0
        {
            let twice = BTreeMap::from([(first.to_string(), value(0))]);
            refused(by_place(1), twice, "multiple values");
        }
        if !taken.iter().any(|p| p.starts_with("**")) {
            let mut kwargs = by_name(0);
            kwargs.insert("no_such_name".to_string(), PyVal::None);
            refused(Vec::new(), kwargs, "'no_such_name'");
        }
        if !taken.iter().any(|p| p.starts_with('*') && p.len() > 1) && !name.ends_with(".info") {
            refused(by_place(places + 1), by_name(places), "takes at most");
        }
        for (p, optional) in &all[nameless..] {
            let mut kwargs = by_name(0);
            kwargs.remove(*p);
            match optional {
                true => {
                    let got = call(Vec::new(), kwargs).unwrap();
                    assert!(got.contains(&None), "{name}: {p}");
                }
                false => refused(Vec::new(), kwargs, &format!("'{p}'")),
            }
        }
    }
}

/// A value that a parameter can have, in Python.
fn sample(function: &str, param: &str) -> &'static str {
    match (function, param) {
        ("Mod.info", "permissions") => "['cvars']",
        ("Mod.hook", "hook") => "'player_take_damage'",
        ("Mod.hook", "only") => "None",
        ("CustomWeapon", "speed") => "250",
        ("Mod.cvar_float" | "Mod.cvar_int", "default") => "7",
        (_, "min") => "1",
        (_, "max") => "5",
        (_, "kind") if function.contains("binary") => "'i16'",
        (_, "numbers") => "[1, 2]",
        (_, "phase") => "'post'",
        (_, "post") => "True",
        (_, "func" | "callback") => "called",
        (_, "url") => "'https://example.com/x'",
        (_, "body" | "payload") => "{'a': 1}",
        (_, "menu") => "Menu('m')",
        (_, "spec") => "CustomWeapon('w')",
        (_, "item_name") => "'weapon_ak47'",
        (_, "sample") => "'weapons/c4_beep1.wav'",
        (_, "src") => "'[en]\\nHI = \"Hello\"\\n'",
        (_, "items") => "['a', ('b', 'c'), ('d', 'e', False)]",
        (_, "timer_id" | "channel" | "weapon_id") => "3",
        (_, "kind") => "1",
        (_, "team") => "'ct'",
        (_, "rgb") => "(1, 2, 3)",
        (_, "rgba" | "rgba2") => "(1, 2, 3, 4)",
        (
            _,
            "origin" | "start" | "end" | "point" | "mins" | "maxs" | "angles" | "velocity"
            | "direction",
        ) => "(1.0, 2.0, 3.0)",
        (_, "code") => "'de'",
        (_, "flag") => "'a'",
        (
            _,
            "enabled" | "has" | "silent" | "flash" | "random_dir" | "suppress" | "repeat"
            | "allow_exit",
        ) => "False",
        (_, "keep_knife" | "preserve_frags" | "alive_only") => "True",
        (
            _,
            "delay_sec" | "interval" | "seconds" | "duration" | "hold" | "fadein" | "fadeout"
            | "fxtime" | "amplitude" | "frequency" | "x" | "y" | "volume" | "damage" | "hp"
            | "speed" | "gravity" | "score" | "radius" | "max_drop" | "max_distance" | "spacing"
            | "amount" | "damage_mult" | "deploy_speed_mult" | "recoil_mult" | "knockback"
            | "fire_rate" | "recoil" | "spread" | "reload_time" | "attenuation",
        ) => "0.75",
        (
            _,
            "text" | "title" | "name" | "label" | "info" | "back" | "next" | "exit" | "key"
            | "table" | "reason" | "model" | "id_name" | "back_label" | "next_label" | "exit_label"
            | "number_color" | "file" | "line" | "map_name" | "classname" | "id" | "version"
            | "author" | "description" | "event_name" | "value" | "default" | "display_name"
            | "v_model" | "p_model" | "w_model" | "fire_sound" | "reload_sound" | "deploy_sound",
        ) => "'abc'",
        _ => "2",
    }
}

/// Runs one line in a hook and says all that came of it.
fn outcome(line: &str) -> String {
    let source = format!(
        "from cs16 import mod, Player, Menu, CustomWeapon\n\
         def called(*args):\n    pass\n\
         @mod.hook(\"round_start\")\n\
         def go(ev):\n    \
             me = Player(0)\n    \
             menu = Menu('shown')\n    \
             weapon = CustomWeapon('own')\n    \
             cvar = mod.get_cvar('there')\n    \
             thing = mod.entity(40)\n    \
             mod.log(repr({line}), menu.title, menu.id)\n"
    );
    let all = Permissions::from_bits_truncate(u32::MAX);
    let made = PyModInstance::from_source("t", "t.py", &source, all, DEFAULT_MEMORY_BYTES);
    let mut plugin = made.unwrap_or_else(|e| panic!("{line}: {e:?}"));
    let hosts = vec!["example.com".to_string()];
    plugin.configure_v2(SharedPlatformServices::new(), hosts, None);
    let client = |slot| ClientSnap {
        slot,
        active: true,
        alive: true,
        team: 2,
        ..ClientSnap::default()
    };
    let thing = EntitySnap {
        index: 40,
        serial: 0,
        classname: "abc".to_string(),
        origin: [0.0; 3],
        velocity: [0.0; 3],
        health: 1.0,
        flags: 0,
    };
    let snapshot = EngineSnapshot {
        clients: vec![client(0), client(2)],
        entities: BTreeMap::from([(40, thing)]),
        cvars: BTreeMap::from([("there".to_string(), "1".to_string())]).into(),
        ..EngineSnapshot::default()
    };
    let ctx = ModExecContext {
        snapshot: &snapshot,
        event: &ActiveEvent::default(),
        storage: &BTreeMap::new(),
        fuel_budget: DEFAULT_FUEL_PER_FRAME,
        live: None,
    };
    match plugin.call_hook(HookId::RoundStart, HookPhase::Post, &ctx) {
        // The work of the call itself differs.
        Ok(done) => format!(
            "{:?} {:?} {:?} {:?} {:?}",
            done.ops, done.timers, done.cancel_timers, done.storage_writes, done.wasi_logs
        ),
        Err(error) => format!("error: {error}"),
    }
}

/// The older functions read their arguments one by one: each of them is called with all of its
/// parameters by place, and by name, and has to do the same.
#[test]
fn the_older_functions_do_the_same_by_place_and_by_name() {
    let on = [
        ("Mod.", "mod."),
        ("Vfx.", "mod.vfx."),
        ("Storage.", "mod.storage."),
        ("Leaderboard.", "mod.leaderboard."),
        ("Menu.", "menu."),
        ("Player.", "me."),
        ("Cvar.", "cvar."),
        ("CustomWeapon.", "weapon."),
    ];
    let live: BTreeSet<String> = live::signatures()
        .flat_map(|(class, _, rows)| rows.into_iter().map(move |r| format!("{class}.{}", r.0)))
        .collect();
    let (mut called, mut errors) = (0, Vec::new());
    for (name, taken) in functions(&stub()) {
        let made = ["Player", "Menu", "CustomWeapon"].contains(&name.as_str());
        let start = on.iter().find(|(class, _)| name.starts_with(class));
        let method = start.map(|(class, on)| format!("{on}{}", &name[class.len()..]));
        let Some(function) = method.or(made.then(|| name.clone())) else {
            continue;
        };
        if live.contains(&name) || taken.is_empty() {
            continue;
        }
        let (all, places) = named(&taken);
        // Both say the same thing, and a call may have only one of them.
        let all: Vec<_> = all
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| name != "Mod.hook" || *p != "post")
            .collect();
        let by_name = |from: usize| {
            let names = all[from.min(all.len())..].iter();
            names.map(|p| format!("{p}={}", sample(&name, p)))
        };
        // `mod.chat_command` and its like want one of these.
        let rest = taken.iter().find(|p| *p == "*commands");
        let rest = rest.map(|_| "'abc'".to_string());
        let first = all[..places].iter().map(|p| sample(&name, p).to_string());
        let place: Vec<_> = first.chain(rest.clone()).chain(by_name(places)).collect();
        let place = outcome(&format!("{function}({})", place.join(", ")));
        let names: Vec<_> = rest.into_iter().chain(by_name(0)).collect();
        let names = outcome(&format!("{function}({})", names.join(", ")));
        assert_eq!(place, names, "{function}");
        // These need a server, or another plugin.
        let asks = ["mod.register_cvar", "cvar."];
        if !asks.iter().any(|a| function.starts_with(a)) {
            errors.extend(
                place
                    .starts_with("error")
                    .then(|| format!("{function}: {place}")),
            );
        }
        called += 1;
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert!(called > 120, "only {called} functions called");
}

#[test]
fn a_wrong_call_says_what_is_wrong() {
    for (line, why) in [
        (
            "me.set_health(health=5)",
            "set_health() got an unexpected keyword argument 'health'; it takes hp",
        ),
        (
            "me.set_health(5, hp=6)",
            "set_health() got multiple values for argument 'hp'",
        ),
        (
            "me.set_health()",
            "set_health() missing required argument 'hp'",
        ),
        (
            "me.set_health(1, 2)",
            "set_health() takes at most 1 argument, not 2",
        ),
        (
            "me.set_health('x')",
            "set_health(): hp must be a number, not str",
        ),
        ("me.respawn(now=1)", "'now'; it takes none"),
        // From the list of bugs.
        ("me.hud('x', color=(1, 2, 3))", "'color'"),
        (
            "mod.players(alive=True)",
            "'alive'; it takes alive_only, team",
        ),
        ("mod.info(id='a', perms=[])", "'perms'"),
        (
            "mod.vfx.sparks((0, 0, 0), slot='x')",
            "sparks(): slot must be a Player or a slot, not str",
        ),
        (
            "mod.center_print('a', slot='x')",
            "slot must be a Player or a slot, not str",
        ),
        (
            "mod.chat_all(None)",
            "chat_all(): text must be a text, not None",
        ),
        (
            "mod.set_timer(1, 5)",
            "set_timer(): callback must be a function, not int",
        ),
    ] {
        let said = outcome(line);
        assert!(said.starts_with("error"), "{line}: {said}");
        assert!(said.contains(why), "{line}: {said}");
        assert!(said.contains("TypeError"), "{line}: {said}");
    }
}

/// `False` by name switched these on, and texts and numbers by name were lost.
#[test]
fn a_keyword_is_never_lost() {
    for (line, op) in [
        ("me.set_godmode(enabled=False)", "enabled: false"),
        ("me.set_noclip(enabled=False)", "enabled: false"),
        ("me.set_defuser(has=False)", "has: false"),
        ("me.set_nvg(has=False)", "has: false"),
        ("me.bar_time(seconds=5)", "seconds: 5"),
        ("me.chat(text='hi')", "text: \"hi\""),
        ("me.print(text='hi')", "text: \"hi\""),
        ("me.center_print(text='hi')", "text: \"hi\""),
        ("mod.chat_all(text='hi')", "text: \"hi\""),
        (
            "me.set_weapon_clip(weapon_id=28, clip=7)",
            "weapon_id: 28, clip: 7",
        ),
        (
            "me.set_bpammo(weapon_id=28, amount=7)",
            "weapon_id: 28, amount: 7",
        ),
        ("me.set_team(team='t')", "team: Terrorist"),
        ("me.set_team('spec')", "team: Spectator"),
        ("me.set_team(2)", "team: Ct"),
        ("mod.storage.get('gone', default='x')", "'x'"),
        ("mod.set_cvar('sv_x', True)", "value: \"1\""),
        ("mod.set_cvar('sv_x', value=False)", "value: \"0\""),
        ("mod.leaderboard.count(table='t')", "0"),
    ] {
        let said = outcome(line);
        assert!(said.contains(op), "{line}: {said}");
    }
}
