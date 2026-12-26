//! The scenario of `live_control.rs` in Rust; the plugin in Go does the same.

use cs_mod_sdk::live::{Answer, Entity};
use cs_mod_sdk::{HookAction, HostBridge, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    host.timer_after(4000, 1, 0);
    0
}

fn scenario(host: &mut impl HostBridge) -> Answer<String> {
    let (bot, other) = (Player::new(0), Entity(2));
    bot.take_buttons(host, 33)?;
    let (held, pressed) = bot.taken_buttons(host)?;
    bot.take_buttons(host, 0)?;
    let hidden = bot.set_sees(host, other, false)?;
    let sees = bot.sees(host, other)?;
    let shown = bot.set_sees(host, other, true)?;
    let refused = bot.set_sees(host, Entity(1), false).unwrap_err();
    Ok(format!("{held} {pressed} {hidden} {sees} {shown} {refused}"))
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
