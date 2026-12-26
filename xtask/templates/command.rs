//! {{name}}: /heal for everybody, /slap NAME for admins.

use std::sync::Mutex;

use cs_mod_sdk::{HookAction, HookId, HookPhase, HostBridge, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

/// Who was healed in this round, by slot.
static HEALED: Mutex<[bool; 32]> = Mutex::new([false; 32]);

pub fn init(host: &mut impl HostBridge) -> i32 {
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    host.hook_register(HookId::RoundStart, HookPhase::Post, 0);
    0
}

pub fn new_round(_: &mut impl HostBridge) -> HookAction {
    *HEALED.lock().unwrap() = [false; 32];
    HookAction::Continue
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    let text = host.hook_arg_str(0).unwrap_or_default();
    let (command, name) = text.split_once(' ').unwrap_or((&text, ""));
    match command {
        "/heal" => heal(host, player),
        "/slap" => slap(host, player, name.trim()),
        _ => return HookAction::Continue,
    }
    HookAction::Supercede // the others do not see the command
}

fn heal(host: &mut impl HostBridge, player: Player) {
    if !player.is_alive(host) {
        player.say(host, "Only the living can be healed.");
        return;
    }
    let slot = usize::from(player.slot());
    if std::mem::replace(&mut HEALED.lock().unwrap()[slot], true) {
        player.say(host, "Only once in a round.");
        return;
    }
    player.set_health(host, 100.0);
    player.say(host, "\x04You are healthy again.");
}

fn slap(host: &mut impl HostBridge, player: Player, name: &str) {
    // The flags are in configs/admins.toml.
    if !player.has_flag(host, 'd') {
        player.say(host, "This is for admins.");
        return;
    }
    let wanted = name.to_lowercase();
    for other in (0..host.player_max_clients()).map(Player::new) {
        let called = other.name(host);
        if !wanted.is_empty()
            && other.is_alive(host)
            && called.to_lowercase().contains(&wanted)
        {
            other.slap(host, 5, true);
            let admin = player.name(host);
            host.say_text(None, &format!("{admin} slapped {called}."));
            return;
        }
    }
    player.say(host, "/slap NAME: nobody alive has this in the name.");
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [
        (HookId::PlayerSay, HookPhase::Pre) => on_say,
        (HookId::RoundStart, HookPhase::Post) => new_round,
    ],
}
