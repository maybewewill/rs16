//! What plugins can do with the server itself, in Rust: each function does what the test of its
//! topic expects. The plugin in Go does the same.

use cs_mod_sdk::live::{Answer, events, fields, map, messages};
use cs_mod_sdk::{Entity, HookAction, HookId, HookPhase, HostBridge, Message, Player, Scheduler, Sound};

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
    Scheduler::after(0.5).run(host, |host| {
        let done = sounds(host);
        told(host, "sounds", done);
    })?;
    Ok(())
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

fn init(host: &mut impl HostBridge) -> i32 {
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
        (HookId::AddToFullPack, HookPhase::Post) => on_pack,
        (HookId::UpdateClientData, HookPhase::Post) => on_client_data,
        (HookId::MapKeyValues, HookPhase::Pre) => on_map_keys,
        (HookId::UserMessage, HookPhase::Pre) => before_message,
        (HookId::UserMessage, HookPhase::Post) => after_message,
    ],
}
