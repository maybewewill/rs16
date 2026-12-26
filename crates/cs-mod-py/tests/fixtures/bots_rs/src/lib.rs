//! The scenario of `live_bots.rs` in Rust; the plugin in Go does the same.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{HookAction, HostBridge, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    host.timer_after(4000, 1, 0);
    0
}

fn scenario(host: &mut impl HostBridge) -> Answer<String> {
    let (bot, other) = (Player::new(0), Player::new(1));
    let mut said = Vec::new();
    for order in 0..5 {
        let taken = match order {
            0 => bot.bot_go(host, [0.0, 0.0, 64.0]),
            1 => bot.bot_hold(host, None),
            2 => bot.bot_hold(host, Some([0.0, 0.0, 64.0])),
            3 => bot.bot_attack(host, other),
            _ => bot.bot_follow(host, other),
        }?;
        let task = bot.bot_task(host)?.ok_or("not a bot")?;
        said.push(format!("{taken} {task}"));
    }
    said.push(format!("{} {}", bot.bot_free(host)?, bot.bot_free(host)?));
    said.push(bot.bot_buy(host, "a car").unwrap_err());
    Ok(said.join(" "))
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
