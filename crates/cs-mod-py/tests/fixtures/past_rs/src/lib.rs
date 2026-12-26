//! The scenario of `live_past.rs` in Rust; the plugin in Go does the same.

use cs_mod_sdk::live::{Answer, Rewind};
use cs_mod_sdk::{HookAction, HostBridge, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    host.timer_after(7000, 1, 0);
    Rewind::keep(host, 10.0).map_or(1, |()| 0)
}

fn scenario(host: &mut impl HostBridge) -> Answer<String> {
    let (bot, other) = (Player::new(0), Player::new(1));
    let mut said = vec![
        // A bot has no screen.
        Rewind::watch(host, bot, other, 1.0, 1.0, 1.0)?,
        Rewind::watching(host, bot)?.is_some(),
        Rewind::unwatch(host, bot)?,
        Rewind::kept(host)? > 2.0,
    ];
    let back = Rewind::back(host, 1.0, 4.0)?.unwrap_or(0.0);
    said.push((1.0..1.6).contains(&back));
    said.push(Rewind::back(host, 1.0, 4.0)?.is_some());
    said.push(Rewind::left(host)?.is_some());
    said.push(Rewind::stop(host)?);
    let said: Vec<String> = said.iter().map(bool::to_string).collect();
    let refused = Rewind::keep(host, -1.0).unwrap_err();
    Ok(format!("{} {refused}", said.join(" ")))
}

fn on_timer(host: &mut impl HostBridge, _: i32, _: i32) -> HookAction {
    let said = scenario(host).unwrap_or_else(|why| why);
    host.storage_set("said", &said);
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [],
    timer: on_timer,
}
