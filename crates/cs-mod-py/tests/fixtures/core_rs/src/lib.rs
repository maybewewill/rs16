//! What plugins can do with the server itself, in Rust: each function does what the test of its
//! topic expects. The plugin in Go does the same.

use cs_mod_sdk::live::acts::{self, Harm, UseType};
use cs_mod_sdk::live::vaults::Vault;
use cs_mod_sdk::live::{
    Answer, ask, clock, events, fields, files, hits, items, map, messages, plugins, server, things,
};
use cs_mod_sdk::{
    Entity, HookAction, HookId, HookPhase, HostBridge, Message, Player, Scheduler, Sound,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn note(host: &mut impl HostBridge, key: &str, word: &str) {
    let before = host.storage_get(key).unwrap_or_default();
    host.storage_set(key, &format!("{before}{word} "));
}

fn told<T>(host: &mut impl HostBridge, key: &str, done: Answer<T>) {
    if let Err(why) = done {
        note(host, key, &why);
    }
}

fn messages_at_load(host: &mut impl HostBridge) -> Answer<()> {
    messages::only(host, "StatusIcon")?;
    host.hook_register(HookId::UserMessage, HookPhase::Pre, 0);
    host.hook_register(HookId::UserMessage, HookPhase::Post, 0);
    Scheduler::after(0.5).run(host, |host| {
        let done = send(host);
        told(host, "messages", done);
    })?;
    Ok(())
}

fn send(host: &mut impl HostBridge) -> Answer<()> {
    let p = Player::new(0);
    let icon = |name: &str| Message::new("StatusIcon").value(1).value(name).to(p);
    // Only told of it afterwards: a plugin is not asked about its own messages.
    icon("own").values([1, 2, 3]).with_hooks().send(host)?;
    icon("silent").send(host)?;
    Message::new("Health")
        .value(5)
        .to(p)
        .with_hooks()
        .send(host)?;
    let light = Message::new("temp_entity").value(27).value([0.0; 3]);
    light
        .values([20, 255, 0, 0, 50, 10])
        .near([0.0; 3])
        .send(host)?;
    let refused = Message::new("Health").value(256).send(host).is_err();
    note(host, "messages", if refused { "refused" } else { "sent" });
    Ok(())
}

fn before_message(host: &mut impl HostBridge) -> HookAction {
    let name = host.hook_arg_str(0).unwrap_or_default();
    let slot = host.hook_arg_i32(0);
    let values = messages::values(host).unwrap_or_default();
    // From the game.
    if [Some(&"c4".into()), Some(&"buyzone".into())].contains(&values.get(1)) {
        return HookAction::Continue;
    }
    if values.get(1) == Some(&"held".into()) {
        return HookAction::Supercede;
    }
    note(host, "messages", &format!("{name} {slot} {}", values.len()));
    let done = messages::set_value(host, 1, "heat");
    told(host, "messages", done);
    HookAction::Continue
}

fn after_message(host: &mut impl HostBridge) -> HookAction {
    let values = messages::values(host).unwrap_or_default();
    for name in ["own", "heat", "held", "silent"] {
        if values.get(1) == Some(&name.into()) {
            note(host, "messages", &format!("after_{name}"));
        }
    }
    HookAction::Continue
}

fn sounds_at_load(host: &mut impl HostBridge) -> Answer<()> {
    host.precache_sound("own/a.wav");
    host.hook_register(HookId::EntitySound, HookPhase::Pre, 0);
    Scheduler::after(0.5).run(host, |host| {
        let done = sounds(host);
        told(host, "sounds", done);
    })?;
    Ok(())
}

/// Answers one of the sounds below.
fn on_sound(host: &mut impl HostBridge) -> HookAction {
    let sample = host.hook_arg_str(1).unwrap_or_default();
    if sample == "own/a.wav" && host.hook_arg_i32(1) == 3 {
        let answer = Sound::new("own/a.wav").channel(5).pitch(90);
        let sent = answer.emit(host, Player::new(0));
        if sent != Ok(true) {
            note(host, "sounds", &format!("{sent:?}"));
        }
    }
    HookAction::Continue
}

fn sounds(host: &mut impl HostBridge) -> Answer<()> {
    let p = Player::new(0);
    let high = Sound::new("own/a.wav").channel(3).pitch(140);
    let high = high.volume(0.5).attenuation(2.0).emit(host, p)?;
    let plain = Sound::new("own/a.wav").emit(host, p)?;
    let missing = Sound::new("missing.wav").emit(host, p)?;
    note(host, "sounds", &format!("{high} {plain} {missing}"));
    if Sound::new("own/a.wav").volume(2.0).emit(host, p).is_err() {
        note(host, "sounds", "refused");
    }
    Ok(())
}

fn map_at_load(host: &mut impl HostBridge) -> Answer<()> {
    host.hook_register(HookId::MapKeyValues, HookPhase::Pre, 0);
    Scheduler::after(0.5).run(host, |host| {
        for e in Entity::by_class(host, "info_player_deathmatch").unwrap_or_default() {
            let name: String = e.get(host, "targetname").unwrap_or_default();
            if !name.is_empty() {
                note(host, "map", &name);
            }
        }
        let done = map::set_lights(host, Some("b"));
        told(host, "map", done);
        let done = map::set_lights(host, None);
        told(host, "map", done);
    })?;
    Ok(())
}

fn on_map_keys(host: &mut impl HostBridge) -> HookAction {
    let keys = map::keys(host).unwrap_or_default();
    if keys.iter().any(|(k, v)| k == "origin" && v == "256 0 64") {
        let class = host.hook_arg_str(0).unwrap_or_default();
        note(host, "map", &format!("{} {class}", keys.len()));
        let done = map::set_key(host, "targetname", Some("first"));
        told(host, "map", done);
        if map::set_key(host, "classname", None).is_err() {
            note(host, "map", "refused");
        }
    }
    HookAction::Continue
}

fn events_at_load(host: &mut impl HostBridge) -> Answer<()> {
    host.hook_register(HookId::Think, HookPhase::Pre, 0);
    host.hook_register(HookId::LogEvent, HookPhase::Post, 0);
    events::only_class(host, HookId::Think, "lamp")?;
    Scheduler::after(0.5).run(host, |host| {
        for class in ["fan", "lamp"] {
            let done = clock(host, class);
            told(host, "events", done);
        }
    })?;
    Ok(())
}

fn clock(host: &mut impl HostBridge, class: &str) -> Answer<()> {
    let e = Entity::create(host, "info_target")?.ok_or("no entity")?;
    e.set(host, "classname", class)?;
    e.set(host, "nextthink", host.time_ms() as f32 / 1000.0 + 0.1)
}

fn on_think(host: &mut impl HostBridge) -> HookAction {
    let class = host.hook_arg_str(0).unwrap_or_default();
    note(host, "events", &class);
    if let (Ok(now), Ok(before)) = (Player(0).buttons(host), Player(0).old_buttons(host)) {
        note(host, "events", &format!("holds_{}", now | before));
    }
    HookAction::Continue
}

fn on_log(host: &mut impl HostBridge) -> HookAction {
    if let Some(what) = events::log_parts(host).get(1) {
        note(host, "events", what);
    }
    HookAction::Continue
}

fn fields_at_load(host: &mut impl HostBridge) -> Answer<()> {
    host.hook_register(HookId::AddToFullPack, HookPhase::Post, 0);
    host.hook_register(HookId::UpdateClientData, HookPhase::Post, 0);
    events::only_class(host, HookId::AddToFullPack, "player")
}

fn on_pack(host: &mut impl HostBridge) -> HookAction {
    let done = fields::set(host, "rendermode", 4)
        .and_then(|()| fields::get::<i32>(host, "renderamt"))
        .and_then(|_| fields::set(host, "renderamt", 77));
    told(host, "fields", done);
    let wrong = fields::set(host, "skin", -1).is_err();
    if wrong && host.storage_get("fields").is_none() {
        note(host, "fields", "refused");
    }
    HookAction::Continue
}

fn on_client_data(host: &mut impl HostBridge) -> HookAction {
    let done = fields::set(host, "fov", 55.0);
    told(host, "fields", done);
    HookAction::Continue
}

fn clock_at_load(host: &mut impl HostBridge) -> Answer<()> {
    Scheduler::after(1.2).run(host, |host| {
        let done = use_clock(host);
        told(host, "clock", done);
    })?;
    Ok(())
}

fn use_clock(host: &mut impl HostBridge) -> Answer<()> {
    let format = "%Y-%m-%d %H:%M:%S";
    let then = clock::moment(host, 1_000_600_000)?;
    let text = clock::format(host, format, Some(then.unix))?;
    let read = clock::parse(host, &text, format)? == Some(then.unix);
    let now = clock::now(host)?;
    note(
        host,
        "clock",
        &format!("{} {} {read} {}", then.year, then.month, now.year > 2001),
    );

    let bank = Vault("bank");
    bank.set(host, "a", "1600")?;
    bank.keep(host, "vip", "yes")?;
    let a = bank.get(host, "a")?.unwrap_or_default();
    let fresh = bank
        .written(host, "a")?
        .is_some_and(|at| (at - now.unix).abs() < 5);
    let kept = bank.written(host, "vip")?.unwrap_or(-1);
    let touched = bank.touch(host, "a")?;
    let gone = bank.prune(host, now.unix + 100)?;
    let keys = bank.keys(host)?.join(",");
    let removed = bank.remove(host, "vip")?;
    let line = format!("{a} {fresh} {kept} {touched} {gone} {keys} {removed}");
    note(host, "clock", &line);

    let (a, b) = (Player(0), Player(1));
    Entity::from(b).set(host, "health", 100.0)?;
    b.set_armor(host, 0, cs_mod_sdk::ArmorKind::None);
    a.reset_stats(host)?;
    b.reset_stats(host)?;
    Entity::from(b).damage(host, 10.0, Harm::by(a))?;
    let all = a.stats(host, None, true)?;
    let from = b.stats_from(host, Some(a))?;
    let against = a.stats_against(host, Some(b))?;
    let line = format!(
        "{} {} {} {} {}",
        all.hits, all.damage, from.damage, against.kills, all.deaths
    );
    note(host, "clock", &line);
    Ok(())
}

fn files_at_load(host: &mut impl HostBridge) -> Answer<()> {
    Scheduler::after(0.5).run(host, |host| {
        let done = use_files(host);
        told(host, "files", done);
    })?;
    Ok(())
}

fn use_files(host: &mut impl HostBridge) -> Answer<()> {
    let there = files::read(host, "logs/day.txt")?.is_some();
    files::write(host, "logs/day.txt", &format!("x{}ß", "ö".repeat(5000)))?;
    let size = files::info(host, "logs/day.txt")?.map_or(0, |i| i.0);
    files::append(host, "logs/day.txt", "!")?;
    let text = files::read(host, "logs/day.txt")?.unwrap_or_default();
    let home = files::list(host, "")?.unwrap_or_default().join(",");
    let logs = files::list(host, "logs")?.unwrap_or_default().join(",");
    for name in ["logs/a.txt", "logs/b.txt"] {
        files::write(host, name, name)?;
    }
    // From the second name on, as many as go into so many bytes: what C++ asks for.
    for (bytes, expected) in [(27, "b.txt"), (28, "b.txt,day.txt")] {
        let args = ["logs".into(), 1.into(), bytes.into()];
        let names: Option<Vec<String>> = ask(host, "file_list", &args)?;
        let names = names.unwrap_or_default().join(",");
        if names != expected {
            note(host, "files", &names);
        }
    }
    for name in ["logs/a.txt", "logs/b.txt"] {
        files::delete(host, name)?;
    }
    let moved = files::rename(host, "logs/day.txt", "old.txt")?;
    let gone = files::delete(host, "logs")?;
    files::log_event(host, "a line")?;
    let refused = files::write(host, "../a.txt", "x").is_err();
    note(
        host,
        "files",
        &format!(
            "{there} {size} {} {} {home} {logs} {moved} {gone} {}",
            text.ends_with("ß!"),
            text.len(),
            if refused { "refused" } else { "written" }
        ),
    );
    let text = files::read_game(host, "mapcycle.txt")?.unwrap_or_default();
    let maps = files::list_game(host, "maps")?
        .unwrap_or_default()
        .join(",");
    let size = files::game_info(host, "maps/de_own.nav")?.map_or(0, |i| i.0);
    let refused = files::read_game(host, "server.cfg").is_err();
    note(host, "files", &format!("{text} {maps} {size} {refused}"));
    files::write(host, "note.txt", "abc")?;
    let hashes = [
        files::hash(host, "abc", "md5")?,
        files::hash_game(host, "mapcycle.txt", "crc32")?.unwrap_or_default(),
        files::hash_file(host, "note.txt", "crc32")?.unwrap_or_default(),
    ];
    note(host, "files", &hashes.join(" "));
    let many: Vec<u8> = (0..=255).cycle().take(7000).collect();
    files::write_bytes(host, "own.dat", &many, false)?;
    files::write_bytes(host, "own.dat", &[255, 0], true)?;
    let back = files::read_bytes(host, "own.dat")?.unwrap_or_default();
    let same = back[..7000] == many && back[7000..] == [255, 0];
    let none = files::read_bytes(host, "none.dat")?.is_none();
    let nav = files::read_game_bytes(host, "maps/de_own.nav")?.unwrap_or_default();
    let nav = String::from_utf8_lossy(&nav);
    note(host, "bytes", &format!("{same} {none} {nav}"));
    Ok(())
}

fn server_at_load(host: &mut impl HostBridge) -> Answer<()> {
    server::set_game_name(host, "Own game")?;
    server::on_pause(host, |host| note(host, "server", "rest"))?;
    server::on_unpause(host, |host| note(host, "server", "back"))?;
    Scheduler::after(0.5).run(host, |host| {
        let line = format!(
            "{} {}",
            server::game_name(host).unwrap_or_default(),
            server::is_dedicated(host).unwrap_or_default()
        );
        note(host, "server", &line);
    })?;
    Ok(())
}

/// These need no permission, or only `entities`.
fn things_at_load(host: &mut impl HostBridge) -> Answer<()> {
    Scheduler::after(0.6).run(host, |host| {
        let done = use_things(host);
        told(host, "things", done);
        let done = look_up(host);
        told(host, "items", done);
    })?;
    Ok(())
}

fn close_parts(host: &mut impl HostBridge, p: Player) -> Answer<()> {
    hits::let_hit(host, Some(&[1, 7]), Some(p), Some(p))?;
    let few = hits::can_hit(host, p, p)?;
    hits::let_hit(host, None, None, None)?;
    let all = hits::can_hit(host, p, p)?.len();
    note(host, "hits", &format!("{few:?} {all}"));
    p.close_menu(host)?;
    Ok(())
}

/// Closes the first radio menu of the first player; the second one stands for another test.
fn menu_at_load(host: &mut impl HostBridge) -> Answer<()> {
    Scheduler::every(0.1, 0).run(host, |host| {
        let p = Player::new(0);
        let Ok(Some(open)) = p.open_menu(host) else {
            return;
        };
        if open.title == "radio2" {
            let done = close_parts(host, p);
            told(host, "hits", done);
        } else if open.title == "radio1" {
            let closed = p.close_menu(host).unwrap_or(false);
            let still = p.open_menu(host).is_ok_and(|open| open.is_some());
            let line = format!("{} {} {closed} {still}", open.plugin.is_none(), open.page);
            note(host, "menu", &line);
        }
    })?;
    Ok(())
}

fn use_things(host: &mut impl HostBridge) -> Answer<()> {
    let rack = Entity::create(host, "armoury_entity")?.ok_or("no entity")?;
    rack.key_value(host, "item", "4")?;
    rack.key_value(host, "count", "3")?;
    rack.spawn(host)?;
    let first = rack.armoury(host)?;
    rack.set_armoury(host, 18, Some(7))?;
    let then = rack.armoury(host)?;
    let gift = rack.hostage(host).is_err();
    let hostage = Entity::create(host, "hostage_entity")?.ok_or("no entity")?;
    hostage.spawn(host)?;
    hostage.set_hostage_leader(host, Some(rack))?;
    hostage.set_hostage_next_use(host, 9.0)?;
    let info = hostage.hostage(host)?;
    let line = format!(
        "{} {} {} {} {gift} {} {}",
        first.0,
        first.1,
        then.0,
        then.1,
        info.leader == Some(rack),
        info.next_use
    );
    note(host, "things", &line);
    hostage.set_hostage_leader(host, None)?;
    let alone = hostage.hostage(host)?.leader.is_none();
    things::give_knives(host, false)?;
    let line = format!("{alone} {}", things::knives_given(host)?);
    note(host, "things", &line);
    Ok(())
}

fn look_up(host: &mut impl HostBridge) -> Answer<()> {
    for name in ["cv47", "vest"] {
        let i = items::item(host, name)?.ok_or("no such item")?;
        let line = format!("{} {} {} {} {}", i.id, i.name, i.kind, i.price, i.ammo);
        note(host, "items", line.trim());
    }
    let none = items::item(host, 2)?.is_none();
    note(host, "items", &none.to_string());
    for p in plugins::plugins(host)? {
        let cvars = p.cvars.join(",");
        let line = format!("{} {} {} {cvars};", p.id, p.language, p.status);
        note(host, "plugins", &line);
    }
    Ok(())
}

fn acts_at_load(host: &mut impl HostBridge) -> Answer<()> {
    host.precache_model("models/w_ak47.mdl");
    Scheduler::after(0.9).run(host, |host| {
        let done = act(host);
        told(host, "acts", done);
    })?;
    Ok(())
}

/// In the hall of the test `live_acts`.
fn act(host: &mut impl HostBridge) -> Answer<()> {
    let e = Entity::create(host, "info_target")?.ok_or("no entity")?;
    e.set_size(host, [-8.0; 3], [8.0; 3])?;
    e.set(host, "origin", [0.0, 300.0, 50.0])?;
    let fell = e.drop_to_floor(host)?;
    let [_, _, z]: [f32; 3] = e.get(host, "origin")?;
    let walked = e.walk(host, 0.0, 10.0)?;
    let [x, ..]: [f32; 3] = e.get(host, "origin")?;
    e.set(host, "model", "models/w_ak47.mdl")?;
    let walk = e.find_sequence(host, "walk")?.ok_or("no sequence")?;
    e.play(host, "walk", 1.0)?;
    let turned = e.set_controller(host, 0, 45.0)?;
    let (_, high) = e.model_box(host, Some(1))?.ok_or("no box")?;
    e.use_it(host, None, UseType::Toggle, 0.0)?;
    e.touch(host, Player(0))?;
    e.think(host)?;
    let hurt = e.damage(host, 10.0, Harm::by(Player(0)))?;
    acts::radius_damage(host, [0.0, 0.0, 3000.0], 10.0, 10.0, Harm::default())?;
    Entity::from(Player(0)).set(host, "origin", [0.0, 0.0, 100.0])?;
    let sees = acts::can_see(host, Player(0), e)?;
    e.set(host, "origin", [900.0, 0.0, 100.0])?;
    let hidden = acts::can_see(host, Player(0), e)?;
    let (rate, speed, loops) = (walk.frame_rate, walk.ground_speed, walk.loops);
    let _ = acts::in_view_cone(host, Player(0), [1.0, 2.0, 3.0], true)?;
    note(
        host,
        "acts",
        &format!(
            "{fell} {z:.0} {walked} {x:.0} {} {rate:.0} {speed:.0} {loops} {turned:.0} {:.0} {sees} \
             {hidden} {hurt}",
            walk.number, high[2]
        ),
    );
    Ok(())
}

fn init(host: &mut impl HostBridge) -> i32 {
    let done = menu_at_load(host);
    told(host, "menu", done);
    let done = things_at_load(host);
    told(host, "things", done);
    let done = server_at_load(host);
    told(host, "server", done);
    let done = clock_at_load(host);
    told(host, "clock", done);
    let done = files_at_load(host);
    told(host, "files", done);
    let done = acts_at_load(host);
    told(host, "acts", done);
    let done = fields_at_load(host);
    told(host, "fields", done);
    let done = events_at_load(host);
    told(host, "events", done);
    let done = map_at_load(host);
    told(host, "map", done);
    let done = sounds_at_load(host);
    told(host, "sounds", done);
    let done = messages_at_load(host);
    told(host, "messages", done);
    0
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [
        (HookId::LogEvent, HookPhase::Post) => on_log,
        (HookId::Think, HookPhase::Pre) => on_think,
        (HookId::EntitySound, HookPhase::Pre) => on_sound,
        (HookId::AddToFullPack, HookPhase::Post) => on_pack,
        (HookId::UpdateClientData, HookPhase::Post) => on_client_data,
        (HookId::MapKeyValues, HookPhase::Pre) => on_map_keys,
        (HookId::UserMessage, HookPhase::Pre) => before_message,
        (HookId::UserMessage, HookPhase::Post) => after_message,
    ],
}
