//! {{name}}: /thunder buys a Desert Eagle that hits twice as hard and throws people back.

use cs_mod_sdk::{
    CustomWeaponBuilder, HookAction, HookId, HookPhase, HostBridge, Player, weapon_id,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

const PRICE: i32 = 2000;

pub fn init(host: &mut impl HostBridge) -> i32 {
    // It looks, sounds and shoots like a Desert Eagle, except for what follows.
    CustomWeaponBuilder::new("thunder", weapon_id::DEAGLE)
        .display_name("Thunder")
        .damage_mult(2.0)
        .clip_size(5)
        .recoil_mult(1.5)
        .knockback(4.0)
        // Own models: .v_model("models/thunder/v_thunder.mdl").p_model(...).w_model(...)
        .register(host);
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    0
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    if host.hook_arg_str(0).as_deref() != Some("/thunder") {
        return HookAction::Continue;
    }
    if !player.is_alive(host) {
        player.say(host, "Only the living can carry weapons.");
    } else if player.money(host) < PRICE {
        player.say(host, &format!("It costs ${PRICE}."));
    } else {
        player.add_money(host, -PRICE, true);
        player.give_custom_weapon(host, "thunder");
        player.set_bpammo(host, weapon_id::DEAGLE, 35);
        player.say(host, "\x04Thunder\x01 is in your hands.");
    }
    HookAction::Supercede // the others do not see the command
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [(HookId::PlayerSay, HookPhase::Pre) => on_say],
}
