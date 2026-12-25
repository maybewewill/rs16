//! The scenario of `live_entities.rs` in Rust; the plugin in Go does the same.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{Entity, HookAction, HookId, HookPhase, HostBridge, Ignore, trace_line};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    // Done when the map starts.
    if let Err(why) = Entity::create(host, "info_target") {
        host.storage_set("said", &why);
        return 0;
    }
    assert!(Entity::by_class(host, "info_target").is_err());
    host.hook_register(HookId::EngCreateEntity, HookPhase::Post, 0);
    host.timer_after(500, 1, 0);
    0
}

fn scenario(host: &mut impl HostBridge) -> Answer<String> {
    let early = Entity::by_class(host, "info_target")?.len();
    let e = Entity::create(host, "info_target")?.ok_or("no entity")?;
    e.set(host, "origin", [100.0, 0.0, 500.0])?;
    e.set(host, "netname", "crate")?;
    e.set(host, "iuser2", -7)?;
    e.set(host, "euser1", e)?;
    e.set(host, "solid", 2)?;
    e.set_size(host, [-8.0; 3], [8.0; 3])?;
    let [x, ..]: [f32; 3] = e.get(host, "origin")?;
    let name: String = e.get(host, "netname")?;
    let number: i32 = e.get(host, "iuser2")?;
    let itself = e.get::<Entity>(host, "euser1")? == e;
    let near = Entity::in_sphere(host, [90.0, 0.0, 500.0], 50.0, Some("info_target"))? == [e];
    let (start, end) = ([0.0, 0.0, 500.0], [200.0, 0.0, 500.0]);
    let hit = trace_line(host, start, end, Ignore::Nothing, None)?;
    let miss = trace_line(host, start, end, Ignore::Nothing, Some(e))?;
    let (hit, miss) = (hit.entity == Some(e), miss.entity.is_none());
    e.remove(host)?;
    let gone = e.set(host, "netname", "ghost").unwrap_err();
    let valid = e.valid(host);
    Ok(format!(
        "{early} {x} {name} {number} {itself} {near} {hit} {miss} {valid} {gone}"
    ))
}

fn on_timer(host: &mut impl HostBridge, _: i32, _: i32) -> HookAction {
    host.storage_set("state", "busy");
    let said = scenario(host).unwrap_or_else(|why| why);
    host.storage_set("said", &said);
    host.storage_set("state", "idle");
    HookAction::Continue
}

/// The entity of the timer comes back as a hook, which must not come while the timer is running.
fn on_create(host: &mut impl HostBridge) -> HookAction {
    let state = host.storage_get("state").unwrap_or_default();
    host.storage_set("heard", &format!("while {state}"));
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [(HookId::EngCreateEntity, HookPhase::Post) => on_create],
    timer: on_timer,
}
