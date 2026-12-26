//! GunGame 26-Level Progression (`gungame`) — Rust -> WASM plugin.
//!
//! Full 26-weapon ladder (`glock18 -> ... -> awp -> hegrenade -> knife`), knife level-steal,
//! instant respawn timer, leader `GlowShell`, cyan `vfx::shockwave_ring` on level-up, and
//! an amber status line with the level, its weapon and the next one.

use std::sync::{Mutex, OnceLock};

use cs_mod_sdk::live::find_target;
use cs_mod_sdk::{
    ArmorKind, HookAction, HookId, HookPhase, HostBridge, Player, TeamKind, cs_mod_init, vfx,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

const LANG_TOML: &str = include_str!("../lang.toml");
/// For [`find_target`]: admins may name themselves.
const ALLOW_SELF: u32 = 2;
const TIMER_RESPAWN: i32 = 20;

const LADDER: [&str; 26] = [
    "glock18",
    "usp",
    "p228",
    "deagle",
    "fiveseven",
    "elite",
    "m3",
    "xm1014",
    "tmp",
    "mac10",
    "mp5navy",
    "ump45",
    "p90",
    "galil",
    "famas",
    "ak47",
    "m4a1",
    "sg552",
    "aug",
    "scout",
    "sg550",
    "g3sg1",
    "m249",
    "awp",
    "hegrenade",
    "knife",
];

#[derive(Default)]
struct GgState {
    levels: [u8; 32],
    leader_slot: Option<u8>,
    /// Who has been alive since they came to the server.
    has_played: [bool; 32],
    /// Who has done nothing in this round. When they have not played yet, they are not at the
    /// computer, or read the menu of the teams and looks.
    idle: [bool; 32],
    /// The death of a team does not end this round.
    round_holds: bool,
}

static STATE: OnceLock<Mutex<GgState>> = OnceLock::new();

fn state() -> &'static Mutex<GgState> {
    STATE.get_or_init(|| Mutex::new(GgState::default()))
}

fn broadcast_tr(host: &mut impl HostBridge, key: &str, args: &[(&str, &str)]) {
    for s in 0..host.player_max_clients() {
        if host.player_is_active(s) {
            Player::new(s).say_tr(host, key, args);
        }
    }
}

fn show_level(host: &mut impl HostBridge, slot: u8, level: u8) {
    let idx = usize::from(level).min(LADDER.len() - 1);
    let weapon = LADDER[idx].to_ascii_uppercase();
    let next = LADDER
        .get(idx + 1)
        .map_or("VICTORY".to_string(), |w| w.to_ascii_uppercase());
    let text = format!("Level {}/{} {weapon} | Next: {next}", idx + 1, LADDER.len());
    Player::new(slot).plain_hud(host, 4, [-1.0, 0.02], [255, 160, 0], &text);
}

fn equip_level(host: &mut impl HostBridge, slot: u8, level: u8) {
    let idx = usize::from(level).min(LADDER.len() - 1);
    let wep = LADDER[idx];
    let p = Player::new(slot);
    p.strip_weapons(host);
    p.give_item(host, "weapon_knife");
    if wep != "knife" {
        p.give_weapon(host, wep);
    }
    p.set_armor(host, 100, ArmorKind::VestHelm);
    show_level(host, slot, level);
}

fn refresh_leader_glow(host: &mut impl HostBridge) {
    let (prev, next_leader) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        let prev = st.leader_slot;
        let mut best_slot = None;
        let mut best_lvl = 0u8;
        for s in 0..host.player_max_clients() {
            if host.player_is_active(s) {
                let lv = st.levels[usize::from(s)];
                if best_slot.is_none() || lv > best_lvl {
                    best_slot = Some(s);
                    best_lvl = lv;
                }
            }
        }
        st.leader_slot = best_slot;
        (prev, best_slot)
    };
    if prev != next_leader {
        if let Some(old) = prev {
            Player::new(old).clear_rendering(host);
        }
        if let Some(new_l) = next_leader {
            Player::new(new_l).set_glow(host, [255, 200, 0], 18);
        }
    }
}

fn advance_player(host: &mut impl HostBridge, slot: u8) {
    let p = Player::new(slot);
    let name = p.name(host);
    let new_level = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        let lv = &mut st.levels[usize::from(slot)];
        *lv = lv.saturating_add(1);
        *lv
    };

    if let Some(pos) = p.origin(host) {
        vfx::shockwave_ring(host, pos, 180.0, [255, 180, 0, 220], 8, 12, None);
    }

    if usize::from(new_level) >= LADDER.len() {
        broadcast_tr(host, "GG_VICTORY", &[("player", &name)]);
        host.center_print(None, &format!("GUNGAME VICTORY: {name}"));
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.levels = [0; 32];
        drop(st);
        for s in 0..host.player_max_clients() {
            if host.player_is_active(s) {
                show_level(host, s, 0);
            }
        }
        host.server_exec("sv_restart 3");
        return;
    }

    equip_level(host, slot, new_level);
    let lv_s = (new_level + 1).to_string();
    let wep = LADDER[usize::from(new_level)].to_ascii_uppercase();
    broadcast_tr(
        host,
        "GG_LEVEL_UP",
        &[("player", &name), ("level", &lv_s), ("weapon", &wep)],
    );
    refresh_leader_glow(host);
}

/// A dead team does not end the round, for its players come back. Somebody new, who has not played
/// yet, gets in with the next round; until then a round ends as in the game.
fn holds_round(host: &impl HostBridge) -> bool {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    let (mut players, mut living, mut new) = ([0; 2], [0; 2], false);
    for slot in 0..host.player_max_clients() {
        let side = match Player::new(slot).team(host) {
            TeamKind::Terrorist => 0,
            TeamKind::Ct => 1,
            _ => continue,
        };
        let alive = host.player_is_alive(slot);
        players[side] += 1;
        living[side] += u8::from(alive);
        new |= !(alive || st.has_played[usize::from(slot)] || st.idle[usize::from(slot)]);
    }
    st.round_holds &= !new && !players.contains(&0);
    st.round_holds && living.contains(&0)
}

/// A command for admins and the server console, for the admin or for the player named by `word`.
fn chosen(host: &mut impl HostBridge, admin: Option<Player>, word: &str) -> Option<Player> {
    if let Some(p) = admin {
        let flags = ['a', 'c', 'h'];
        if !flags.into_iter().any(|flag| p.has_flag(host, flag)) {
            p.say_tr(host, "GG_NO_ACCESS", &[]);
            return None;
        }
        if word.is_empty() {
            return Some(p);
        }
    }
    find_target(host, admin, word, ALLOW_SELF).ok().flatten()
}

#[cs_mod_init]
pub fn init_mod(host: &mut impl HostBridge) -> i32 {
    host.lang_load_toml(LANG_TOML);
    host.hook_register(HookId::RoundStart, HookPhase::Post, 0);
    host.hook_register(HookId::RoundEndCheck, HookPhase::Pre, 0);
    host.hook_register(HookId::PlayerSpawn, HookPhase::Post, 0);
    host.hook_register(HookId::PlayerKilled, HookPhase::Post, 0);
    host.hook_register(HookId::ClientDisconnect, HookPhase::Post, 0);
    host.hook_register(HookId::CanBuyItem, HookPhase::Pre, 0);
    host.hook_register(HookId::ClientCommand, HookPhase::Pre, 0);
    host.hook_register(HookId::ServerCommand, HookPhase::Pre, 0);
    host.register_command("gg_kill");
    0
}

pub fn dispatch_hook(host: &mut impl HostBridge, hook: HookId, phase: HookPhase) -> HookAction {
    match (hook, phase) {
        (HookId::RoundStart, HookPhase::Post) => {
            let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
            st.round_holds = true;
            st.idle = [true; 32];
            HookAction::Continue
        }
        (HookId::RoundEndCheck, HookPhase::Pre) => match holds_round(host) {
            true => HookAction::Supercede,
            false => HookAction::Continue,
        },
        (HookId::ServerCommand, HookPhase::Pre) => {
            if host.hook_arg_str(0).as_deref() != Some("gg_kill") {
                return HookAction::Continue;
            }
            let word = host.hook_arg_str(1).unwrap_or_default();
            if let Some(p) = chosen(host, None, word.trim()) {
                advance_player(host, p.slot());
            }
            HookAction::Handled
        }
        (HookId::CanBuyItem, HookPhase::Pre) => {
            let p = Player::new(host.hook_arg_i32(0).clamp(0, 31) as u8);
            let text = p.tr(host, "GG_NO_BUY", &[]);
            p.center_print(host, &text);
            HookAction::Supercede
        }
        (HookId::PlayerSpawn, HookPhase::Post) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let lv = {
                let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                st.has_played[usize::from(slot)] = host.player_is_alive(slot);
                st.levels[usize::from(slot)]
            };
            equip_level(host, slot, lv);
            HookAction::Continue
        }
        (HookId::PlayerKilled, HookPhase::Post) => {
            let victim = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let killer = host.hook_arg_i32(1);
            let team_kill = host.hook_arg_i32(5) != 0;
            let weapon = host.hook_arg_str(0).unwrap_or_default();
            if killer >= 0 && killer != i32::from(victim) && !team_kill {
                let kslot = killer.clamp(0, 31) as u8;
                if weapon.eq_ignore_ascii_case("knife") {
                    let v_name = Player::new(victim).name(host);
                    let k_name = Player::new(kslot).name(host);
                    let v_level = {
                        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                        let v_lv = &mut st.levels[usize::from(victim)];
                        *v_lv = v_lv.saturating_sub(1);
                        *v_lv
                    };
                    show_level(host, victim, v_level);
                    broadcast_tr(
                        host,
                        "GG_STEAL",
                        &[("killer", &k_name), ("victim", &v_name)],
                    );
                }
                advance_player(host, kslot);
            }
            host.timer_after(2000, TIMER_RESPAWN, i32::from(victim));
            HookAction::Continue
        }
        (HookId::ClientDisconnect, HookPhase::Post) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            {
                let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                st.levels[usize::from(slot)] = 0;
                st.has_played[usize::from(slot)] = false;
            }
            refresh_leader_glow(host);
            HookAction::Continue
        }
        (HookId::ClientCommand, HookPhase::Pre) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            state().lock().unwrap_or_else(|e| e.into_inner()).idle[usize::from(slot)] = false;
            let cmd = host.hook_arg_str(0).unwrap_or_default();
            if cmd.eq_ignore_ascii_case("gg_kill") {
                let word = host.hook_arg_str(1).unwrap_or_default();
                if let Some(p) = chosen(host, Some(Player::new(slot)), word.trim()) {
                    advance_player(host, p.slot());
                }
                return HookAction::Handled;
            }
            HookAction::Continue
        }
        _ => HookAction::Continue,
    }
}

pub fn dispatch_timer(host: &mut impl HostBridge, cb_id: i32, arg: i32) -> HookAction {
    if cb_id == TIMER_RESPAWN {
        let slot = arg.clamp(0, 31) as u8;
        if host.player_is_active(slot) {
            Player::new(slot).respawn(host);
        }
    }
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init_mod,
    hook: dispatch_hook,
    timer: dispatch_timer,
}
