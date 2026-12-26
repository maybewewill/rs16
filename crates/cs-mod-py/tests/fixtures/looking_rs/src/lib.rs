//! Looks at a floor, at an entity of another plugin and at the times. The plugin in Go does the
//! same.

use cs_mod_sdk::{Entity, HookAction, HostBridge, call_times, trace_texture};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    host.timer_repeat(500, 1, 0);
    0
}

fn look(host: &mut impl HostBridge) -> Result<String, String> {
    let (start, end) = ([-608.0, -64.0, 40.0], [-608.0, -64.0, -40.0]);
    let floor = trace_texture(host, start, end, None)?;
    let up = trace_texture(host, end, end, None)?;
    let mut makers = Vec::new();
    for e in Entity::by_class(host, "info_target")? {
        makers.push(e.maker(host)?.unwrap_or_default());
    }
    let start = Entity::by_class(host, "info_player_start")?[0];
    let nobody = start.maker(host)?.is_none();
    let times = call_times(host)?.unwrap_or_default();
    let own = times.iter().find(|t| t.plugin == "looking_rs");
    let own = own.map(|t| (t.what.clone(), t.calls, t.ms > 0.0 && t.worst >= t.ms));
    Ok(format!("{floor:?} {up:?} {makers:?} {nobody} {own:?}"))
}

fn on_timer(host: &mut impl HostBridge, _: i32, _: i32) -> HookAction {
    let said = look(host).unwrap_or_else(|why| why);
    host.storage_set("said", &said);
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [],
    timer: on_timer,
}
