//! {{name}}: one bullet each. A hit kills and gives the next bullet; the knife always works.

use std::sync::Mutex;

use cs_mod_sdk::{
    HookAction, HookId, HookPhase, HostBridge, HudMessageSpec, Player, Scheduler, weapon_id,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

/// Kills that win the round.
const WINS: u32 = 10;
/// Seconds.
const RESPAWN: f32 = 2.0;

/// Kills in this round, by slot.
static KILLS: Mutex<[u32; 32]> = Mutex::new([0; 32]);

pub fn init(host: &mut impl HostBridge) -> i32 {
    for (hook, phase) in [
        (HookId::RoundStart, HookPhase::Post),
        (HookId::PlayerSpawn, HookPhase::Post),
        (HookId::PlayerTakeDamage, HookPhase::Pre),
        (HookId::PlayerKilled, HookPhase::Post),
        (HookId::RoundEndCheck, HookPhase::Pre),
        (HookId::CanBuyItem, HookPhase::Pre),
    ] {
        host.hook_register(hook, phase, 0);
    }
    let _ = Scheduler::every(1.0, 0).run(host, |host| score(host));
    let _ = Scheduler::every(RESPAWN, 0).run(host, |host| back(host));
    0
}

pub fn new_round(_: &mut impl HostBridge) -> HookAction {
    *KILLS.lock().unwrap() = [0; 32];
    HookAction::Continue
}

pub fn armed(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    player.strip_weapons(host);
    player.give_item(host, "weapon_knife");
    player.give_item(host, "weapon_deagle");
    load(host, player);
    HookAction::Continue
}

fn load(host: &mut impl HostBridge, player: Player) {
    player.set_weapon_clip(host, weapon_id::DEAGLE, 1);
    player.set_bpammo(host, weapon_id::DEAGLE, 0);
}

pub fn every_hit_kills(host: &mut impl HostBridge) -> HookAction {
    let (victim, attacker) = (host.hook_arg_i32(0), host.hook_arg_i32(1));
    if attacker < 0 || attacker == victim {
        return HookAction::Continue;
    }
    host.hook_set_override_f32(1000.0);
    HookAction::Override
}

pub fn killed(host: &mut impl HostBridge) -> HookAction {
    let (victim, killer) = (host.hook_arg_i32(0), host.hook_arg_i32(1));
    if killer < 0 || killer == victim {
        return HookAction::Continue;
    }
    let killer = Player::new(killer as u8);
    load(host, killer);
    let kills = {
        let all = &mut KILLS.lock().unwrap()[usize::from(killer.slot())];
        *all += 1;
        *all
    };
    if kills == WINS {
        let name = killer.name(host);
        host.center_print(None, &format!("{name} wins!"));
        host.server_exec("sv_restartround 3");
    }
    HookAction::Continue
}

/// Everybody who is dead comes back, also who joined late, for this round may never end.
fn back(host: &mut impl HostBridge) {
    for player in (0..host.player_max_clients()).map(Player::new) {
        if !player.is_alive(host) {
            player.respawn(host);
        }
    }
}

/// For `RoundEndCheck`, so the round goes on when a team is dead, and for `CanBuyItem`.
pub fn never(_: &mut impl HostBridge) -> HookAction {
    HookAction::Supercede
}

fn score(host: &mut impl HostBridge) {
    let kills = *KILLS.lock().unwrap();
    let mut best: Vec<_> = (0..32u8).filter(|s| kills[usize::from(*s)] > 0).collect();
    best.sort_by_key(|s| std::cmp::Reverse(kills[usize::from(*s)]));
    let lines: Vec<_> = best
        .iter()
        .take(3)
        .map(|s| format!("{}: {}", Player::new(*s).name(host), kills[usize::from(*s)]))
        .collect();
    if !lines.is_empty() {
        host.hud_message(&HudMessageSpec {
            text: lines.join("\n"),
            x: 0.02,
            y: 0.2,
            slot: None, // for everybody
            channel: 1,
            rgba1: [255; 4],
            rgba2: [255; 4],
            effect: 0,
            fadein: 0.0,
            hold: 1.2,
            fadeout: 0.0,
            fxtime: 0.0,
        });
    }
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [
        (HookId::RoundStart, HookPhase::Post) => new_round,
        (HookId::PlayerSpawn, HookPhase::Post) => armed,
        (HookId::PlayerTakeDamage, HookPhase::Pre) => every_hit_kills,
        (HookId::PlayerKilled, HookPhase::Post) => killed,
        (HookId::RoundEndCheck, HookPhase::Pre) => never,
        (HookId::CanBuyItem, HookPhase::Pre) => never,
    ],
}
