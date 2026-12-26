//! Going back in time ([`EngineApi::go_back`]). The engine copies the entities and calls the game
//! for the rest: [`save`] copies what the game knows besides them and [`restore`] puts it back.
//! [`hud`] lets the HUDs run backwards while everybody watches the way back.
//!
//! A player that came after the copy was made is no part of it and keeps what it has; so does a
//! spectator that flies about. Everything that lasts longer than a round (the votes, the message
//! of the day, the map cycle, the voice masks) stays as it is, and so do the random numbers: a
//! game that goes on from the same moment twice need not go the same way.

use std::collections::{BTreeMap, HashMap, VecDeque};

use cs_engine::{EdictId, EngineApi, MsgDest};
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

use crate::menus::Menu;
use crate::observer::{FFADE_IN, screen_fade_color};
use crate::player::{ArmorType, Player};
use crate::teams::JoinState;
use crate::weapons::{MAX_AMMO_SLOTS, WeaponId};
use crate::{GameState, MAX_PLAYERS, PracticeImpact, RoundDamageEntry};
use crate::{messages, player, rules};

pub(crate) mod hud;

/// What the game knows besides its entities, at one moment.
#[derive(Clone)]
pub(crate) struct Saved {
    last_ct_spawn: Option<EdictId>,
    last_t_spawn: Option<EdictId>,
    players: Box<[Option<Player>; MAX_PLAYERS]>,
    num_terrorist_wins: i32,
    num_ct_wins: i32,
    rules: crate::rules::Rules,
    map_info: Option<crate::zones::MapInfo>,
    view_forward: Vec3,
    delay_keys: HashMap<EdictId, crate::targets::DelayKeys>,
    hostage_nav: crate::hostage_localnav::LocalNavManager,
    next_hostage_number: u8,
    bots: crate::bots::BotsState,
    global_states: BTreeMap<String, i32>,
    map_fog: Option<([u8; 3], f32)>,
    weather: u8,
    client_check: (usize, f64),
    bodyque: Vec<EdictId>,
    bodyque_head: usize,
    world_sounds: Vec<(Vec3, i32, f64, i32)>,
    practice_impacts: VecDeque<PracticeImpact>,
    round_damage: [[RoundDamageEntry; MAX_PLAYERS]; MAX_PLAYERS],
    damage_printed: [bool; MAX_PLAYERS],
    kz_players: Vec<crate::kz::KzPlayerState>,
    weapon_bindings: BTreeMap<(u8, WeaponId), String>,
    vehicle_drivers: HashMap<EdictId, u8>,
}

/// Copies the state of the game. Every field is named here, so a new one has to be put on one of
/// the two sides.
pub(crate) fn save(g: &GameState) -> Saved {
    let GameState {
        last_ct_spawn,
        last_t_spawn,
        players,
        num_terrorist_wins,
        num_ct_wins,
        rules,
        map_info,
        view_forward,
        delay_keys,
        hostage_nav,
        next_hostage_number,
        bots,
        global_states,
        map_fog,
        weather,
        client_check,
        bodyque,
        bodyque_head,
        world_sounds,
        practice_impacts,
        round_damage,
        damage_printed,
        kz,
        custom_weapons,
        vehicle_drivers,
        // These stay as they are.
        is_czero: _,
        motd: _,
        map_cycle: _,
        map_cycle_file: _,
        join_counter: _,
        init_hud_global: _,
        briefings: _,
        briefing: _,
        rng: _,
        pm_shared: _,
        vfs: _,
        map_votes: _,
        kick_votes: _,
        map_vote_counts: _,
        display_title: _,
        voice: _,
        hook_sink: _,
        no_knives: _,
        sentences: _,
        unspawned: _,
        // Sent already, the plugins are still to hear of them.
        plugin_texts: _,
        // Only set during a purchase or a call of a hook.
        call: _,
        bullet_turn: _,
        quick_buying: _,
        shield_refused: _,
        // [`hud`] has taken those away that are not dead any more.
        corpses: _,
        #[cfg(feature = "test-hooks")]
            dispatch_log: _,
    } = g;
    Saved {
        last_ct_spawn: *last_ct_spawn,
        last_t_spawn: *last_t_spawn,
        players: players.clone(),
        num_terrorist_wins: *num_terrorist_wins,
        num_ct_wins: *num_ct_wins,
        rules: rules.clone(),
        map_info: *map_info,
        view_forward: *view_forward,
        delay_keys: delay_keys.clone(),
        hostage_nav: hostage_nav.clone(),
        next_hostage_number: *next_hostage_number,
        bots: bots.snapshot(),
        global_states: global_states.clone(),
        map_fog: *map_fog,
        weather: *weather,
        client_check: *client_check,
        bodyque: bodyque.clone(),
        bodyque_head: *bodyque_head,
        world_sounds: world_sounds.clone(),
        practice_impacts: practice_impacts.clone(),
        round_damage: *round_damage,
        damage_printed: *damage_printed,
        kz_players: kz.players.to_vec(),
        weapon_bindings: custom_weapons.bindings().clone(),
        vehicle_drivers: vehicle_drivers.clone(),
    }
}

/// Puts back what [`save`] copied; the entities are already those of then, and the time is. The
/// slots in `kept` (bit `n` for slot `n`) stay as they are, only their clocks go `seconds` back.
pub(crate) fn restore(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    saved: &Saved,
    seconds: f64,
    kept: u32,
) {
    let is_kept = |slot: usize| kept & (1 << slot) != 0;
    // Somebody came or left since then.
    let mut others = false;
    for (slot, then) in saved.players.iter().enumerate() {
        if is_kept(slot) {
            others |= then.is_some() || g.players[slot].is_some();
            if let Some(p) = &mut g.players[slot] {
                p.go_back(seconds);
            }
            continue;
        }
        let now = std::mem::replace(&mut g.players[slot], then.clone());
        if let (Some(now), Some(then)) = (now, &mut g.players[slot]) {
            keep_what_the_client_knows(then, now);
        }
        g.kz.players[slot] = saved.kz_players[slot].clone();
    }
    g.last_ct_spawn = saved.last_ct_spawn;
    g.last_t_spawn = saved.last_t_spawn;
    g.num_terrorist_wins = saved.num_terrorist_wins;
    g.num_ct_wins = saved.num_ct_wins;
    g.rules = saved.rules.clone();
    g.map_info = saved.map_info;
    g.view_forward = saved.view_forward;
    g.delay_keys = saved.delay_keys.clone();
    g.hostage_nav = saved.hostage_nav.clone();
    g.next_hostage_number = saved.next_hostage_number;
    g.bots.restore(&saved.bots);
    g.global_states = saved.global_states.clone();
    g.map_fog = saved.map_fog;
    g.weather = saved.weather;
    g.client_check = saved.client_check;
    g.bodyque = saved.bodyque.clone();
    g.bodyque_head = saved.bodyque_head;
    g.world_sounds = saved.world_sounds.clone();
    g.practice_impacts = saved.practice_impacts.clone();
    g.round_damage = saved.round_damage;
    g.damage_printed = saved.damage_printed;
    let keeps = |slot: u8| is_kept(usize::from(slot));
    g.custom_weapons.go_back(&saved.weapon_bindings, keeps);
    g.vehicle_drivers = saved.vehicle_drivers.clone();

    for slot in 0..MAX_PLAYERS as u8 {
        if g.players[usize::from(slot)].is_none() {
            continue;
        }
        if is_kept(usize::from(slot)) {
            messages::sync_round_timer(g, eng, slot);
        } else {
            player::userinfo_changed(g, eng, slot);
            tell_everything(g, eng, slot);
        }
    }
    if others {
        find_the_bomb(g, eng, kept);
        rules::check_win_conditions(g, eng);
    }
}

/// `then` is the player as it was; what its client was told or chose since stays.
fn keep_what_the_client_knows(then: &mut Player, now: Player) {
    then.game_hud_initialized = now.game_hud_initialized;
    then.reads_briefing = now.reads_briefing;
    then.display_history = now.display_history;
    then.autobuy = now.autobuy;
    then.rebuy = now.rebuy;
    then.hud.ignore_radio = now.hud.ignore_radio;
    // The name and the ignored chat.
    then.chat = now.chat;
    // Who was about to pick a team gets the menu again.
    then.menu = now.menu;
    if then.joining == JoinState::PickingTeam {
        then.joining = JoinState::ShowTeamSelect;
        then.menu = Menu::Off;
    }
}

/// Starts the HUD of `slot` over, with the player it now shows. Like a respawn does, but without
/// the map's `game_playerspawn`: nobody spawns. The numbers follow with the player's next command,
/// for what goes with them (the battery of the flashlight, the damage) is part of the game.
fn tell_everything(g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) {
    let to = MsgDest::One(slot);
    let now = eng.time() as f32;
    let id = eng.client_edict(slot);
    let light = eng
        .ent(id)
        .is_some_and(|v| v.effects & crate::suit::EF_DIMLIGHT != 0);
    let Some(p) = g.players[usize::from(slot)].as_mut() else {
        return;
    };
    p.client_health = -1;
    p.client_battery = -1;
    p.client_hide_hud = -1;
    p.client_fov = 0;
    p.ammo_last = [-1; MAX_AMMO_SLOTS];
    p.f_weapon = false;
    p.train_new = true;
    p.obs.weapon = -1;
    p.obs.c4_state = 0;
    p.obs.has_defuser = false;
    p.info_next_time = 0.0;
    p.hud.forget_status_bar();
    let zones = p.signals;
    p.signals.signal_again();
    if p.init_hud {
        // It has just spawned, its next command starts the HUD.
        return;
    }
    let (kevlar, battery, night_vision) = (p.kevlar, p.flash_battery, p.night_vision_on);
    let progress = (p.progress_start, p.progress_end);
    let flash = Flash::of(p, now);

    eng.send_usermsg(to, &CsUserMsg::ResetHud);
    messages::start_hud(g, eng, slot);
    let helmet = u8::from(kevlar == ArmorType::VestHelm);
    eng.send_usermsg(to, &CsUserMsg::ArmorType(helmet));
    messages::send_raw(eng, to, "Flashlight", &[u8::from(light), battery as u8]);
    eng.send_usermsg(to, &CsUserMsg::NvgToggle(night_vision));
    screen_fade_color(
        eng,
        slot,
        [255; 3],
        flash.fade,
        flash.hold,
        flash.alpha,
        FFADE_IN,
    );
    let (length, passed) = match progress {
        (start, end) if end > now => ((end - start).round() as i32, now - start),
        _ => (0, 0.0),
    };
    player::set_progress_bar_time2(g, eng, slot, length, passed);
    crate::buy::handle_signals(g, eng, slot);
    // Showing it again changed nothing.
    if let Some(p) = g.players[usize::from(slot)].as_mut() {
        (p.progress_start, p.progress_end) = progress;
        p.signals = zones;
    }
}

/// What is left of the white of a flashbang.
#[derive(Default)]
struct Flash {
    fade: f32,
    hold: f32,
    alpha: u8,
}

impl Flash {
    fn of(p: &Player, now: f32) -> Self {
        let whole = p.blind_start_time + p.blind_hold_time;
        let left = whole + p.blind_fade_time - now;
        if p.blind_start_time == 0.0 || left <= 0.0 || p.blind_fade_time <= 0.0 {
            return Self::default();
        }
        let part = (left / p.blind_fade_time).min(1.0);
        Self {
            fade: p.blind_fade_time * part,
            hold: (whole - now).max(0.0),
            alpha: (p.blind_alpha as f32 * part) as u8,
        }
    }
}

/// The player that carried the bomb then may have left since, and one that came since may carry
/// it now: there has to be one bomb, not none and not two.
fn find_the_bomb(g: &mut GameState, eng: &mut EngineApi<'_>, kept: u32) {
    let carriers: Vec<u8> = (0..MAX_PLAYERS as u8)
        .filter(|slot| {
            let p = g.players[usize::from(*slot)].as_ref();
            p.is_some_and(|p| p.has_c4)
        })
        .collect();
    let (newcomers, others): (Vec<u8>, Vec<u8>) =
        carriers.iter().partition(|slot| kept & (1 << **slot) != 0);
    let lies_somewhere = rules::is_there_a_bomb(eng);
    if !others.is_empty() || lies_somewhere {
        for slot in newcomers {
            crate::inventory::remove_player_item(g, eng, slot, WeaponId::C4);
            if let Some(p) = &mut g.players[usize::from(slot)] {
                p.has_c4 = false;
            }
            crate::buy::set_bomb_icon(g, eng, slot, false);
        }
    } else if newcomers.is_empty() && g.rules.map_has_bomb_target() && !g.rules.is_freeze_period() {
        rules::give_c4_to_terrorists(g, eng);
    }
}

/// The client of `slot` looks through the eyes of another player and gets the scope and the
/// crosshair for it, or it looks through its own again and gets back what it had.
pub(crate) fn watch_view(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
    eye: Option<&cs_engine::Eye>,
) {
    let Some(eye) = eye else {
        if let Some(p) = g
            .players
            .get_mut(usize::from(slot))
            .and_then(Option::as_mut)
        {
            p.client_fov = 0;
            p.f_weapon = false;
            p.obs.weapon = -1;
            let fov = p.fov;
            messages::set_fov(g, eng, slot, fov);
        }
        return;
    };
    let watched = g.players.get(usize::from(eye.whose));
    let weapon = watched
        .and_then(Option::as_ref)
        .and_then(|p| p.active_item)
        .map_or(0, |id| id as u8);
    let fov = if eye.fov > 0.0 { eye.fov as u8 } else { 90 };
    messages::send_fov(eng, slot, fov);
    messages::cur_weapon(eng, slot, 1, weapon, 0);
}

/// Whether what a client typed has to wait until the game goes on. Chatting and picking a team
/// need not: the one changes nothing, the other is asked again when it was too early.
pub(crate) fn has_to_wait(g: &GameState, eng: &EngineApi<'_>, slot: u8, command: &str) -> bool {
    let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    eng.going_back().is_some()
        && player.is_some_and(|p| p.joining == JoinState::Joined)
        && !["say", "say_team"]
            .iter()
            .any(|c| command.eq_ignore_ascii_case(c))
}

/// The sound a gun's client event makes ([`cs_engine::GameDll::sound_of_event`]): played
/// backwards there is no event, for that would show the muzzle flash of a shot forwards.
pub(crate) fn sound_of_event(script: &str) -> Option<&'static str> {
    Some(match script.strip_prefix("events/")?.strip_suffix(".sc")? {
        "ak47" => "weapons/ak47-1.wav",
        "aug" => "weapons/aug-1.wav",
        "awp" => "weapons/awp1.wav",
        "createexplo" => "weapons/explode3.wav",
        "createsmoke" => "weapons/sg_explode.wav",
        "deagle" => "weapons/deagle-1.wav",
        "elite_left" | "elite_right" => "weapons/elite_fire.wav",
        "famas" => "weapons/famas-1.wav",
        "fiveseven" => "weapons/fiveseven-1.wav",
        "g3sg1" => "weapons/g3sg1-1.wav",
        "galil" => "weapons/galil-1.wav",
        "glock18" => "weapons/glock18-2.wav",
        "knife" => "weapons/knife_slash1.wav",
        "m249" => "weapons/m249-1.wav",
        "m3" => "weapons/m3-1.wav",
        "m4a1" => "weapons/m4a1_unsil-1.wav",
        "mac10" => "weapons/mac10-1.wav",
        "mp5n" => "weapons/mp5-1.wav",
        "p228" => "weapons/p228-1.wav",
        "p90" => "weapons/p90-1.wav",
        "scout" => "weapons/scout_fire-1.wav",
        "sg550" => "weapons/sg550-1.wav",
        "sg552" => "weapons/sg552-1.wav",
        "tmp" => "weapons/tmp-1.wav",
        "ump45" => "weapons/ump45-1.wav",
        "usp" => "weapons/usp_unsil-1.wav",
        "xm1014" => "weapons/xm1014-1.wav",
        _ => return None,
    })
}
