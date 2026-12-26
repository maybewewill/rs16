//! Zombie Plague Biohazard (`zombie_plague`) server mod — Rust -> WASM (`side = "both"`).
//!
//! Features:
//! - A `GameMode`: after five seconds one player, chosen by chance, becomes a zombie and a terrorist,
//!   all others are counter-terrorists. Whom a zombie hits is one, too, where they stand. The
//!   zombies win when no human is left, the humans when no zombie is or when the time is over
//! - `zp_infect [player]`: an admin chooses a zombie, during the five seconds the first one
//! - Zombies have the body and the claws of the server's own zombie model (`PlayerClass`)
//! - 3 Zombie classes (`Classic`, `Raptor`, `Tank`) selectable via `/zclass`, claws only, NVG
//!   enabled, bullet knockback
//! - Human Ammo Packs earned per damage dealt + Extra-Items shop (`/shop`, `/zp`):
//!   - **Golden AK-47** via declarative `CustomWeaponBuilder` (`register_custom_weapon`)
//!   - **Frost Grenade** (`vfx::shockwave_ring` cyan freeze ring)
//!   - **LaserMine** (`vfx::laser_beam` tripwire)
//! - Auto-downloaded VGUI2 Biohazard client HUD (`zp_hud` custom usermsg); original clients get
//!   the same as a HUD text.

use std::sync::{Mutex, OnceLock};

use cs_mod_sdk::live::files::log_event;
use cs_mod_sdk::live::{Answer, GameMode, PlayerClass, Side, find_target};
use cs_mod_sdk::{
    CustomWeaponBuilder, HookAction, HookId, HookPhase, HostBridge, MENU_EXIT, PaginatedMenu,
    Player, cs_mod_init, vfx, weapon_id,
};

cs_mod_sdk::cs16_wasm_host_bridge!();

const LANG_TOML: &str = include_str!("../lang.toml");
const CB_SHOP_MENU: i32 = 1;
const CB_CLASS_MENU: i32 = 2;
const TIMER_UNFREEZE: i32 = 31;
const TIMER_WELCOME: i32 = 32;
const TIMER_LASERMINE_TICK: i32 = 33;
const TIMER_FROST_TICK: i32 = 34;

const LASERMINE_TRIP_RADIUS_SQ: f32 = 42.0 * 42.0;
const LASERMINE_DAMAGE: f32 = 600.0;
const LASERMINE_LIFETIME_MS: i64 = 45_000;
const FROST_FUSE_MS: i64 = 1_400;
const DMG_BLAST: u32 = 1 << 6;

const HUMANS: &str = "humans";
const ZOMBIES: &str = "zombies";
const MODE: GameMode = GameMode {
    countdown: 5.0,
    time_wins: HUMANS,
    infect: true,
    auto: true,
    ..GameMode::named("Zombie Plague")
};
/// For [`find_target`]: admins may name themselves, and only living players.
const ALLOW_SELF: u32 = 2;
const ONLY_ALIVE: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZombieClass {
    Classic,
    Raptor,
    Tank,
}

impl ZombieClass {
    fn stats(self) -> (&'static str, f32, f32) {
        match self {
            Self::Classic => ("Classic Zombie", 2200.0, 260.0),
            Self::Raptor => ("Raptor Zombie", 1400.0, 310.0),
            Self::Tank => ("Tank Zombie", 4000.0, 225.0),
        }
    }

    /// The same for the server, with the body of a zombie. Each hit is enough for an infection.
    fn class(self) -> PlayerClass {
        let (name, health, speed) = self.stats();
        PlayerClass {
            health: Some(health),
            speed: Some(speed),
            model: "zombie",
            knife_damage: Some(1000.0),
            weapons: Some(""),
            ..PlayerClass::named(name)
        }
    }

    const ALL: [Self; 3] = [Self::Classic, Self::Raptor, Self::Tank];
}

#[derive(Clone, Copy)]
struct LaserMine {
    owner: u8,
    start: [f32; 3],
    end: [f32; 3],
    expires_ms: i64,
    last_beam_ms: i64,
}

#[derive(Clone, Copy)]
struct PendingFrost {
    ent_index: u16,
    thrower: u8,
    last_origin: [f32; 3],
    detonate_at_ms: i64,
}

struct ZpState {
    zclass: [ZombieClass; 32],
    ammo_packs: [u32; 32],
    dmg_accum: [f32; 32],
    frost_nades: [u8; 32],
    mines: Vec<LaserMine>,
    mine_timer_armed: bool,
    pending_frosts: Vec<PendingFrost>,
    frost_timer_armed: bool,
}

impl Default for ZpState {
    fn default() -> Self {
        Self {
            zclass: [ZombieClass::Classic; 32],
            ammo_packs: [25; 32],
            dmg_accum: [0.0; 32],
            frost_nades: [0; 32],
            mines: Vec::new(),
            mine_timer_armed: false,
            pending_frosts: Vec::new(),
            frost_timer_armed: false,
        }
    }
}

static STATE: OnceLock<Mutex<ZpState>> = OnceLock::new();

fn state() -> &'static Mutex<ZpState> {
    STATE.get_or_init(|| Mutex::new(ZpState::default()))
}

fn send_zp_hud(host: &mut impl HostBridge, slot: u8, zombie: bool, ap: u32) {
    let clamped = ap.min(u32::from(u16::MAX)) as u16;
    let payload = [
        u8::from(zombie),
        (clamped & 0xFF) as u8,
        (clamped >> 8) as u8,
    ];
    host.send_custom_usermsg(Some(slot), "zp_hud", &payload);
    let (side, command, rgb) = if zombie {
        ("ZOMBIE", "/zclass", [80, 255, 80])
    } else {
        ("HUMAN", "/shop", [96, 176, 255])
    };
    let text = format!("BIOHAZARD ZP | {side} | AP: {ap} | {command}");
    Player::new(slot).plain_hud(host, 4, [-1.0, 0.02], rgb, &text);
}

/// The classes, and the rounds of the mode.
fn open_mode(host: &mut impl HostBridge) -> Answer<()> {
    for zclass in ZombieClass::ALL {
        let class = zclass.class();
        class.open(host)?;
        class.on_begin(host, move |host, p| becomes_zombie(host, p, zclass))?;
    }
    MODE.open(host)?;
    MODE.side(
        host,
        Side {
            team: "ct",
            sound: "radio/ctwin.wav",
            ..Side::named(HUMANS)
        },
    )?;
    MODE.side(
        host,
        Side {
            class: ZombieClass::Classic.stats().0,
            team: "t",
            first: 1.0,
            sound: "zombie/zo_alert10.wav",
            ..Side::named(ZOMBIES)
        },
    )?;
    MODE.on_countdown(host, |host, left| {
        tell_all(host, "ZP_COUNTDOWN", &[("secs", &left.to_string())]);
    })?;
    MODE.on_begin(host, |host| {
        let first = MODE.players(host, ZOMBIES).unwrap_or_default();
        let names: Vec<String> = first.into_iter().map(|p| p.name(host)).collect();
        tell_all(host, "ZP_OUTBREAK", &[("player", &names.join(", "))]);
    })?;
    MODE.on_infect(host, |host, victim, attacker| {
        let (victim, attacker) = (victim.name(host), attacker.name(host));
        for p in everybody(host) {
            let args = [("victim", victim.as_str()), ("attacker", &attacker)];
            p.say_tr(host, "ZP_INFECTED", &args);
        }
    })?;
    MODE.on_end(host, |host, side| match side.as_deref() {
        Some(ZOMBIES) => tell_all(host, "ZP_ZOMBIES_WIN", &[]),
        Some(HUMANS) => tell_all(host, "ZP_HUMANS_WIN", &[]),
        _ => {}
    })
}

fn everybody(host: &impl HostBridge) -> Vec<Player> {
    let slots = 0..host.player_max_clients();
    let here = slots.filter(|s| host.player_is_active(*s));
    here.map(Player::new).collect()
}

/// In the middle of the screen, for each player in their language.
fn tell_all(host: &mut impl HostBridge, key: &str, args: &[(&str, &str)]) {
    for p in everybody(host) {
        let text = p.tr(host, key, args);
        p.center_print(host, &text);
    }
}

fn is_zombie(host: &mut impl HostBridge, slot: u8) -> bool {
    let side = MODE.side_of(host, Player::new(slot));
    side.is_ok_and(|side| side.as_deref() == Some(ZOMBIES))
}

/// The server has made a zombie of the player. All begin as the classic one.
fn becomes_zombie(host: &mut impl HostBridge, p: Player, zclass: ZombieClass) {
    let i = usize::from(p.slot());
    let (chosen, ap) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.mines.retain(|m| m.owner != p.slot());
        (st.zclass[i], st.ammo_packs[i])
    };
    if chosen != zclass {
        let _ = chosen.class().give(host, p);
        return;
    }
    p.set_nvg(host, true);
    if let Some(pos) = p.origin(host) {
        vfx::aura_light(host, pos, 28, [64, 255, 64], 15, 10, None);
    }
    send_zp_hud(host, p.slot(), true, ap);
}

/// `zp_infect [player]`; without a player the admin becomes a zombie. `admin` is `None` for the
/// console of the server.
fn infect_command(host: &mut impl HostBridge, admin: Option<Player>, word: &str) {
    if let Some(p) = admin
        && !['a', 'c', 'h']
            .into_iter()
            .any(|flag| p.has_flag(host, flag))
    {
        p.say_tr(host, "ZP_NO_ACCESS", &[]);
        return;
    }
    let target = match admin {
        Some(p) if word.is_empty() => Some(p).filter(|p| host.player_is_alive(p.slot())),
        _ => find_target(host, admin, word, ALLOW_SELF | ONLY_ALIVE)
            .ok()
            .flatten(),
    };
    if let Some(p) = target {
        let _ = MODE.put(host, p, ZOMBIES);
    }
}

fn trigger_frost_nova(host: &mut impl HostBridge, origin: [f32; 3], caster: u8) {
    vfx::shockwave_ring(host, origin, 240.0, [0, 220, 255, 240], 10, 14, None);
    for zp in MODE.players(host, ZOMBIES).unwrap_or_default() {
        if let Some(zpos) = zp.origin(host) {
            let dx = zpos[0] - origin[0];
            let dy = zpos[1] - origin[1];
            let dz = zpos[2] - origin[2];
            if dx * dx + dy * dy + dz * dz <= 240.0 * 240.0 {
                zp.set_maxspeed(host, 1.0);
                zp.set_glow(host, [0, 210, 255], 24);
                zp.screen_fade(host, 0.4, 2.5, 0, [0, 180, 255, 120]);
                host.timer_after(3000, TIMER_UNFREEZE, i32::from(zp.slot()));
            }
        }
    }
    Player::new(caster).say_tr(host, "ZP_FROST_CAST", &[]);
}

fn point_to_segment_dist_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len_sq = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len_sq <= 1e-6 {
        0.0
    } else {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len_sq).clamp(0.0, 1.0)
    };
    let cx = a[0] + ab[0] * t - p[0];
    let cy = a[1] + ab[1] * t - p[1];
    let cz = a[2] + ab[2] * t - p[2];
    cx * cx + cy * cy + cz * cz
}

fn deploy_lasermine(host: &mut impl HostBridge, slot: u8) {
    let p = Player::new(slot);
    let start = p.origin(host).unwrap_or([0.0, 0.0, 0.0]);
    let end = p
        .aim_origin(host)
        .unwrap_or([start[0] + 192.0, start[1], start[2]]);
    let now = host.time_ms();
    let should_arm = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if st.mines.len() >= 16 {
            st.mines.remove(0);
        }
        st.mines.push(LaserMine {
            owner: slot,
            start,
            end,
            expires_ms: now + LASERMINE_LIFETIME_MS,
            last_beam_ms: now,
        });
        if !st.mine_timer_armed {
            st.mine_timer_armed = true;
            true
        } else {
            false
        }
    };
    vfx::laser_beam(host, start, end, [0, 255, 128, 255], 40, 4, 0, None);
    host.emit_sound(p.edict_index(), 0, "weapons/c4_beep1.wav", 0.8);
    if should_arm {
        host.timer_after(100, TIMER_LASERMINE_TICK, 0);
    }
    p.say_tr(host, "ZP_LASER_PLACED", &[]);
}

fn tick_lasermines(host: &mut impl HostBridge) {
    let now = host.time_ms();
    let mines_snap = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.mines.retain(|m| m.expires_ms > now);
        if st.mines.is_empty() {
            st.mine_timer_armed = false;
            return;
        }
        st.mines.clone()
    };

    let zombies = MODE.players(host, ZOMBIES).unwrap_or_default();
    let zombie_positions: Vec<(Player, [f32; 3])> = zombies
        .into_iter()
        .filter_map(|z| Some((z, z.origin(host)?)))
        .collect();

    let mut remaining = Vec::with_capacity(mines_snap.len());
    for mut mine in mines_snap {
        let mut tripped_at: Option<(Player, [f32; 3])> = None;
        for &(z, zpos) in &zombie_positions {
            if point_to_segment_dist_sq(zpos, mine.start, mine.end) <= LASERMINE_TRIP_RADIUS_SQ {
                tripped_at = Some((z, zpos));
                break;
            }
        }
        if let Some((z, zpos)) = tripped_at {
            vfx::explosion(host, zpos, 25, 0, None);
            vfx::sparks(host, zpos, None);
            z.damage(
                host,
                Some(Player::new(mine.owner)),
                LASERMINE_DAMAGE,
                DMG_BLAST,
            );
            continue;
        }
        if now - mine.last_beam_ms >= 3500 {
            mine.last_beam_ms = now;
            vfx::laser_beam(
                host,
                mine.start,
                mine.end,
                [0, 255, 128, 255],
                40,
                4,
                0,
                None,
            );
        }
        remaining.push(mine);
    }

    let rearm = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.mines = remaining;
        if st.mines.is_empty() {
            st.mine_timer_armed = false;
            false
        } else {
            true
        }
    };
    if rearm {
        host.timer_after(100, TIMER_LASERMINE_TICK, 0);
    }
}

fn tick_pending_frosts(host: &mut impl HostBridge) {
    let now = host.time_ms();
    let pending = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if st.pending_frosts.is_empty() {
            st.frost_timer_armed = false;
            return;
        }
        std::mem::take(&mut st.pending_frosts)
    };

    let mut still_flying = Vec::new();
    let mut detonations = Vec::new();
    for mut fg in pending {
        if fg.ent_index > 0
            && let Some(cur_pos) = host.ent_get_origin(fg.ent_index)
        {
            fg.last_origin = cur_pos;
        }
        if now >= fg.detonate_at_ms {
            detonations.push(fg);
        } else {
            still_flying.push(fg);
        }
    }

    let rearm = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        st.pending_frosts.extend(still_flying);
        if st.pending_frosts.is_empty() {
            st.frost_timer_armed = false;
            false
        } else {
            true
        }
    };

    for fg in detonations {
        trigger_frost_nova(host, fg.last_origin, fg.thrower);
        host.emit_sound(0, 0, "debris/glass1.wav", 1.0);
        if fg.ent_index > 0 {
            vfx::kill_beam(host, fg.ent_index, None);
            host.ent_remove(fg.ent_index);
        }
    }
    if rearm {
        host.timer_after(100, TIMER_FROST_TICK, 0);
    }
}

/// The items of the shop are for living humans; tells everybody else so.
fn may_buy(host: &mut impl HostBridge, slot: u8) -> bool {
    let ok = !is_zombie(host, slot) && host.player_is_alive(slot);
    if !ok {
        Player::new(slot).say_tr(host, "ZP_HUMANS_ONLY", &[]);
    }
    ok
}

fn open_shop_menu(host: &mut impl HostBridge, slot: u8) {
    if !may_buy(host, slot) {
        return;
    }
    let p = Player::new(slot);
    let ap = state().lock().unwrap_or_else(|e| e.into_inner()).ammo_packs[usize::from(slot)];
    let title = format!("\\y{} \\r[{ap} AP]\\w", p.tr(host, "ZP_SHOP_TITLE", &[]));
    PaginatedMenu::new(title, CB_SHOP_MENU)
        .item("Golden AK-47 (1.5x DMG) \\R\\y15 AP\\w", "golden_ak47")
        .item("Frost Grenade (Freeze Ring) \\R\\y8 AP\\w", "frost_nade")
        .item("LaserMine Tripwire \\R\\y10 AP\\w", "lasermine")
        .display_to(host, slot, 0, 20);
}

fn open_class_menu(host: &mut impl HostBridge, slot: u8) {
    let p = Player::new(slot);
    let title = format!("\\y{}\\w", p.tr(host, "ZP_CLASS_TITLE", &[]));
    PaginatedMenu::new(title, CB_CLASS_MENU)
        .item("Classic Zombie \\R\\y2200 HP / Balanced\\w", "classic")
        .item("Raptor Zombie \\R\\y1400 HP / Fast\\w", "raptor")
        .item("Tank Zombie \\R\\y4000 HP / Heavy\\w", "tank")
        .display_to(host, slot, 0, 20);
}

#[cs_mod_init]
pub fn init_mod(host: &mut impl HostBridge) -> i32 {
    host.lang_load_toml(LANG_TOML);
    host.precache_sound("weapons/ak47-1.wav");
    host.precache_sound("weapons/c4_beep1.wav");
    host.precache_sound("debris/glass1.wav");

    // Use stock retail AK-47 models so Golden AK-47 never references unshipped custom `.mdl`
    // files, combined with a distinct golden glow/aura on equip.
    CustomWeaponBuilder::new("golden_ak47", weapon_id::AK47)
        .display_name("Golden AK-47")
        .v_model("models/v_ak47.mdl")
        .p_model("models/p_ak47.mdl")
        .w_model("models/w_ak47.mdl")
        .fire_sound("weapons/ak47-1.wav")
        .damage_mult(1.5)
        .clip_size(35)
        .knockback(1.8)
        .cost(15)
        .register(host);

    if let Err(why) = open_mode(host) {
        let _ = log_event(host, &format!("Zombie Plague does not start: {why}"));
    }

    host.hook_register(HookId::RoundStart, HookPhase::Pre, 0);
    host.hook_register(HookId::RoundStart, HookPhase::Post, 0);
    host.hook_register(HookId::PlayerSpawn, HookPhase::Post, 0);
    host.hook_register(HookId::ClientPutInServer, HookPhase::Post, 0);
    host.hook_register(HookId::ClientDisconnect, HookPhase::Post, 0);
    host.hook_register(HookId::PlayerTakeDamage, HookPhase::Pre, 0);
    host.hook_register(HookId::PlayerTakeDamage, HookPhase::Post, 0);
    host.hook_register(HookId::CanBuyItem, HookPhase::Pre, 0);
    host.hook_register(HookId::CanHavePlayerItem, HookPhase::Pre, 0);
    host.hook_register(HookId::GrenadeThrow, HookPhase::Post, 0);
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    host.hook_register(HookId::ClientCommand, HookPhase::Pre, 0);
    host.hook_register(HookId::ServerCommand, HookPhase::Pre, 0);
    host.register_command("zp_shop");
    host.register_command("zp_infect");
    0
}

pub fn dispatch_hook(host: &mut impl HostBridge, hook: HookId, phase: HookPhase) -> HookAction {
    match (hook, phase) {
        (HookId::RoundStart, HookPhase::Pre) => {
            // The mode takes only the class of its side away.
            for p in everybody(host) {
                for zclass in ZombieClass::ALL {
                    let _ = zclass.class().take(host, p);
                }
            }
            HookAction::Continue
        }
        (HookId::RoundStart, HookPhase::Post) => {
            let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
            st.frost_nades = [0; 32];
            st.mines.clear();
            st.mine_timer_armed = false;
            st.pending_frosts.clear();
            st.frost_timer_armed = false;
            HookAction::Continue
        }
        (HookId::PlayerSpawn, HookPhase::Post) => {
            let p = Player::new(host.hook_arg_i32(0).clamp(0, 31) as u8);
            let ap =
                state().lock().unwrap_or_else(|e| e.into_inner()).ammo_packs[usize::from(p.slot())];
            p.clear_rendering(host);
            p.set_nvg(host, false);
            send_zp_hud(host, p.slot(), false, ap);
            HookAction::Continue
        }
        (HookId::ClientPutInServer, HookPhase::Post) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let ap =
                state().lock().unwrap_or_else(|e| e.into_inner()).ammo_packs[usize::from(slot)];
            send_zp_hud(host, slot, false, ap);
            host.timer_after(30, TIMER_WELCOME, i32::from(slot));
            HookAction::Continue
        }
        (HookId::ClientDisconnect, HookPhase::Post) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as usize;
            let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
            st.mines.retain(|m| usize::from(m.owner) != slot);
            st.frost_nades[slot] = 0;
            st.dmg_accum[slot] = 0.0;
            HookAction::Continue
        }
        (HookId::CanBuyItem, HookPhase::Pre) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            if is_zombie(host, slot) {
                let p = Player::new(slot);
                let text = p.tr(host, "ZP_NO_BUY", &[]);
                p.center_print(host, &text);
                return HookAction::Supercede;
            }
            HookAction::Continue
        }
        (HookId::CanHavePlayerItem, HookPhase::Pre) => {
            // The rounds of this mode have no bomb.
            match host.hook_arg_i32(1) as u8 {
                weapon_id::C4 => HookAction::Supercede,
                _ => HookAction::Continue,
            }
        }
        (HookId::PlayerTakeDamage, HookPhase::Pre) => {
            let victim = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let attacker = host.hook_arg_i32(1);
            // Also with `mp_friendlyfire 1` nobody hurts their own side.
            if attacker >= 0 && attacker != i32::from(victim) {
                let attacker = Player::new(attacker.clamp(0, 31) as u8);
                let side = MODE.side_of(host, attacker).ok().flatten();
                if side.is_some() && MODE.side_of(host, Player::new(victim)) == Ok(side) {
                    return HookAction::Supercede;
                }
            }
            HookAction::Continue
        }
        (HookId::PlayerTakeDamage, HookPhase::Post) => {
            let victim = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let attacker = host.hook_arg_i32(1);
            let dmg = host.hook_arg_f32(0).max(0.0);
            if attacker >= 0 && attacker != i32::from(victim) && dmg > 0.0 {
                let att = attacker.clamp(0, 31) as u8;
                if !is_zombie(host, att) && is_zombie(host, victim) {
                    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                    st.dmg_accum[usize::from(att)] += dmg;
                    while st.dmg_accum[usize::from(att)] >= 200.0 {
                        st.dmg_accum[usize::from(att)] -= 200.0;
                        st.ammo_packs[usize::from(att)] =
                            st.ammo_packs[usize::from(att)].saturating_add(1);
                    }
                    let ap = st.ammo_packs[usize::from(att)];
                    drop(st);
                    send_zp_hud(host, att, false, ap);
                }
            }
            HookAction::Continue
        }
        (HookId::GrenadeThrow, HookPhase::Post) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let wid = host.hook_arg_i32(1) as u8;
            let ent_index = host.hook_arg_i32(2).clamp(0, i32::from(u16::MAX)) as u16;
            if wid == weapon_id::FLASHBANG {
                let init_pos = if ent_index > 0 {
                    host.ent_get_origin(ent_index)
                } else {
                    None
                }
                .or_else(|| Player::new(slot).origin(host))
                .unwrap_or([0.0; 3]);
                let now = host.time_ms();
                let zombie = is_zombie(host, slot);
                let should_arm = {
                    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                    let idx = usize::from(slot);
                    if zombie {
                        false
                    } else {
                        st.frost_nades[idx] = st.frost_nades[idx].saturating_sub(1);
                        st.pending_frosts.push(PendingFrost {
                            ent_index,
                            thrower: slot,
                            last_origin: init_pos,
                            detonate_at_ms: now + FROST_FUSE_MS,
                        });
                        if !st.frost_timer_armed {
                            st.frost_timer_armed = true;
                            true
                        } else {
                            false
                        }
                    }
                };
                if ent_index > 0 {
                    vfx::follow_trail(host, ent_index, [0, 220, 255, 220], 15, 4, None);
                }
                if should_arm {
                    host.timer_after(100, TIMER_FROST_TICK, 0);
                }
            }
            HookAction::Continue
        }
        (HookId::ClientCommand, HookPhase::Pre) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let cmd = host
                .hook_arg_str(0)
                .unwrap_or_default()
                .to_ascii_lowercase();
            match cmd.as_str() {
                "zp_shop" => {
                    open_shop_menu(host, slot);
                    HookAction::Handled
                }
                "zp_infect" => {
                    let word = host.hook_arg_str(1).unwrap_or_default();
                    infect_command(host, Some(Player::new(slot)), word.trim());
                    HookAction::Handled
                }
                _ => HookAction::Continue,
            }
        }
        (HookId::ServerCommand, HookPhase::Pre) => {
            if host.hook_arg_str(0).as_deref() != Some("zp_infect") {
                return HookAction::Continue;
            }
            let word = host.hook_arg_str(1).unwrap_or_default();
            infect_command(host, None, word.trim());
            HookAction::Handled
        }
        (HookId::PlayerSay, HookPhase::Pre) => {
            let slot = host.hook_arg_i32(0).clamp(0, 31) as u8;
            let msg = host.hook_arg_str(0).unwrap_or_default();
            let tok = msg
                .trim()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            match tok.as_str() {
                "/shop" | "/zp" => {
                    open_shop_menu(host, slot);
                    HookAction::Supercede
                }
                "/zclass" => {
                    open_class_menu(host, slot);
                    HookAction::Supercede
                }
                "/frost" => {
                    let pos = Player::new(slot).origin(host).unwrap_or([0.0; 3]);
                    trigger_frost_nova(host, pos, slot);
                    HookAction::Supercede
                }
                "/lm" => {
                    deploy_lasermine(host, slot);
                    HookAction::Supercede
                }
                _ => HookAction::Continue,
            }
        }
        _ => HookAction::Continue,
    }
}

pub fn dispatch_timer(host: &mut impl HostBridge, cb_id: i32, arg: i32) -> HookAction {
    match cb_id {
        TIMER_UNFREEZE => {
            let slot = arg.clamp(0, 31) as u8;
            if is_zombie(host, slot) {
                let zclass =
                    state().lock().unwrap_or_else(|e| e.into_inner()).zclass[usize::from(slot)];
                let p = Player::new(slot);
                p.set_maxspeed(host, zclass.stats().2);
                // Those without the body of a zombie glow, as the server has made them.
                if p.model(host).as_deref() == Ok("zombie") {
                    p.clear_rendering(host);
                } else {
                    p.set_glow(host, [80, 255, 80], 16);
                }
            }
        }
        TIMER_WELCOME => {
            let slot = arg.clamp(0, 31) as u8;
            if host.player_is_active(slot) {
                Player::new(slot).center_print(host, "ZOMBIE OUTBREAK!");
            }
        }
        TIMER_LASERMINE_TICK => {
            tick_lasermines(host);
        }
        TIMER_FROST_TICK => {
            tick_pending_frosts(host);
        }
        _ => {}
    }
    HookAction::Continue
}

pub fn dispatch_menu(
    host: &mut impl HostBridge,
    cb_id: i32,
    slot: u8,
    _menu_id: u32,
    item_index: i32,
) -> HookAction {
    if item_index == MENU_EXIT {
        return HookAction::Handled;
    }
    let info = host.hook_arg_str(0).unwrap_or_default();
    let p = Player::new(slot);
    match cb_id {
        CB_SHOP_MENU => {
            // The menu may still be open after an infection.
            if !may_buy(host, slot) {
                return HookAction::Handled;
            }
            let cost: u32 = match info.as_str() {
                "golden_ak47" => 15,
                "frost_nade" => 8,
                "lasermine" => 10,
                _ => return HookAction::Handled,
            };
            let (ok, have) = {
                let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                let cur = st.ammo_packs[usize::from(slot)];
                if cur >= cost {
                    st.ammo_packs[usize::from(slot)] = cur - cost;
                    (true, cur - cost)
                } else {
                    (false, cur)
                }
            };
            if !ok {
                let c_s = cost.to_string();
                let h_s = have.to_string();
                p.say_tr(host, "ZP_NO_AP", &[("cost", &c_s), ("have", &h_s)]);
                return HookAction::Handled;
            }
            send_zp_hud(host, slot, false, have);
            match info.as_str() {
                "golden_ak47" => {
                    p.give_custom_weapon(host, "golden_ak47");
                    p.set_glow(host, [255, 200, 0], 12);
                    if let Some(pos) = p.origin(host) {
                        vfx::aura_light(host, pos, 20, [255, 210, 64], 10, 12, None);
                    }
                    p.say_tr(host, "ZP_BOUGHT_GOLD_AK", &[("cost", "15")]);
                }
                "frost_nade" => {
                    {
                        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                        st.frost_nades[usize::from(slot)] =
                            st.frost_nades[usize::from(slot)].saturating_add(1);
                    }
                    p.give_item(host, "weapon_flashbang");
                    p.say(host, "\x04[ZP]\x01 Frost Grenade equipped — throw flashbang to freeze nearby zombies.");
                }
                "lasermine" => deploy_lasermine(host, slot),
                _ => {}
            }
        }
        CB_CLASS_MENU => {
            let chosen = match info.as_str() {
                "raptor" => ZombieClass::Raptor,
                "tank" => ZombieClass::Tank,
                _ => ZombieClass::Classic,
            };
            state().lock().unwrap_or_else(|e| e.into_inner()).zclass[usize::from(slot)] = chosen;
            if is_zombie(host, slot) {
                let _ = chosen.class().give(host, p);
            }
            p.say_tr(host, "ZP_CLASS_PICKED", &[("class", chosen.stats().0)]);
        }
        _ => {}
    }
    HookAction::Handled
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init_mod,
    hook: dispatch_hook,
    timer: dispatch_timer,
    menu: dispatch_menu,
}
