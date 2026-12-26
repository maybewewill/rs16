//! {{name}}: /thunder buys a heavy Desert Eagle whose hits call down lightning.

use cs_mod_sdk::live::custom::{CustomWeapon, Hit};
use cs_mod_sdk::{HookAction, HookId, HookPhase, HostBridge, Player, vfx, weapon_id};

cs_mod_sdk::cs16_wasm_host_bridge!();

const THUNDER: &str = "{{id}}";
const PRICE: i32 = 2000;

pub fn init(host: &mut impl HostBridge) -> i32 {
    // It looks like the weapon it is made of. What is left out here is as with that one, too.
    CustomWeapon::new(THUNDER, weapon_id::DEAGLE)
        .name("Thunder")
        .damage(1.6) // times that of a Desert Eagle
        .fire_rate(0.6) // 6 shots in the time of 10
        .clip(4)
        .reserve(20)
        .speed(230.0) // how fast one runs with it; a Desert Eagle has 250
        .price(PRICE)
        .fire_sound("weapons/electro5.wav") // a file of the game, so every player has it
        // Own models: .v_model("models/thunder/v_thunder.mdl").p_model(...).w_model(...)
        .register(host);
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    let ready = CustomWeapon::on_hit(host, THUNDER, lightning);
    i32::from(ready.is_err()) // anything but 0: the plugin does not start
}

fn lightning(host: &mut impl HostBridge, hit: Hit) {
    let Some([x, y, z]) = hit.victim.origin(host) else {
        return;
    };
    let (body, sky) = ([x, y, z], [x, y, z + 600.0]);
    vfx::laser_beam(host, body, sky, [120, 170, 255, 255], 4, 40, 40, None);
    vfx::aura_light(host, body, 40, [120, 170, 255], 3, 15, None);
    host.ent_set_velocity(hit.victim.edict_index(), [0.0, 0.0, 300.0]); // up into the air
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    if host.hook_arg_str(0).as_deref() != Some("/thunder") {
        return HookAction::Continue;
    }
    if player.buy_custom_weapon(host, THUNDER) == Ok(true) {
        player.say(host, "\x04Thunder\x01 is in your hands.");
    } else {
        player.say(host, &format!("Thunder costs ${PRICE} and is for the living."));
    }
    HookAction::Supercede // the others do not see the command
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [(HookId::PlayerSay, HookPhase::Pre) => on_say],
}
