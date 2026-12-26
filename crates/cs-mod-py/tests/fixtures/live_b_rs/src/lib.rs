//! The scenarios of the `live_<topic>.rs` tests of reads, commands, weapons, round and files, in
//! Rust. Each topic notes under its own key.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::live::custom::CustomWeapon;
use cs_mod_sdk::live::round::{Round, time_left};
use cs_mod_sdk::live::weapons::bomb;
use cs_mod_sdk::live::{add_command, commands};
use cs_mod_sdk::{Cvar, HookAction, HostBridge, Player};

cs_mod_sdk::cs16_wasm_host_bridge!();

fn init(host: &mut impl HostBridge) -> i32 {
    // Done when the map starts.
    if let Err(why) = Cvar::register(host, "wasm_speed", "50", "how fast", 0, Some(1.0), None) {
        host.storage_set("cvars", &why);
    }
    host.timer_after(1500, 1, 0);
    custom(host);
    0
}

/// A weapon of its own; what happens with it is noted.
fn custom(host: &mut impl HostBridge) {
    // 26 is `CSW_DEAGLE`.
    CustomWeapon::new("wasm_gun", 26)
        .name("Wasm")
        .clip(4)
        .damage(0.5)
        .register(host);
    let shot = CustomWeapon::on_shot(host, "wasm_gun", |host, p| {
        host.storage_set("shot", &p.0.to_string());
    });
    let hit = CustomWeapon::on_hit(host, "wasm_gun", |host, hit| {
        let what = format!("{} {}", hit.victim.0, hit.damage > 1.0);
        host.storage_set("hit", &what);
    });
    if let Err(why) = shot.and(hit) {
        host.storage_set("shot", &why);
    }
}

fn cvars(host: &mut impl HostBridge) -> Answer<String> {
    let cvar = Cvar::find(host, "Wasm_Speed")?.ok_or("no cvar")?;
    let start = cvar.value(host)?;
    cvar.set_bounds(host, Some(1.0), Some(10.0))?;
    let held = cvar.int(host)?;
    let info = cvar.info(host)?;
    cvar.set(host, "0")?;
    let low = cvar.value(host)?;
    let secret = Cvar::find(host, "rcon_password").is_err();
    let none = Cvar::find(host, "no_such_cvar")?.is_none();
    Ok(format!(
        "{start} {held} {low} {} {} {:?} {secret} {none}",
        info.default, info.description, info.max
    ))
}

fn players(host: &mut impl HostBridge) -> Answer<String> {
    let p = Player(0);
    p.set_gravity(host, 0.5);
    p.set_info(host, "wasm_key", "word")?;
    p.set_vip(host, true)?;
    Ok(format!(
        "{} {} {} {} {:.1} {} {} {}",
        p.authorized(host)?,
        p.userid(host)? > 0,
        i32::from(p.last_attacker(host)?.player.is_none()),
        p.footsteps(host)?,
        p.gravity(host)?,
        p.vip(host)?,
        p.info(host, "wasm_key")?,
        p.aiming_at(host, 100.0)?.distance <= 100.0,
    ))
}

fn weapons(host: &mut impl HostBridge) -> Answer<String> {
    let p = Player(0);
    p.give_item(host, "weapon_ak47");
    let ak = p.weapon(host, Some(28))?.ok_or("no ak47")?;
    ak.set_clip(host, 7)?;
    ak.set_reserve(host, 40)?;
    let clip = ak.clip(host)?;
    Ok(format!(
        "{clip} {} {}",
        ak.reserve(host)?,
        bomb(host)?.is_none()
    ))
}

fn round(host: &mut impl HostBridge) -> Answer<String> {
    let number = Round.number(host)?;
    let freeze = Round.freeze(host)?;
    let score = Round.ct_score(host)?;
    Ok(format!("{number} {freeze} {score} {}", time_left(host)?))
}

fn command(host: &mut impl HostBridge) -> Answer<String> {
    add_command(host, "wasm_cmd", true, "does things", 0)?;
    let all = commands(host)?.len();
    let p = Player(0);
    Ok(format!(
        "{all} {} {}",
        p.has_access(host, 0)?,
        p.has_access(host, 1 << 30)?
    ))
}

fn on_timer(host: &mut impl HostBridge, _: i32, _: i32) -> HookAction {
    let said = cvars(host).unwrap_or_else(|why| why);
    host.storage_set("cvars", &said);
    let said = players(host).unwrap_or_else(|why| why);
    host.storage_set("players", &said);
    let said = weapons(host).unwrap_or_else(|why| why);
    host.storage_set("weapons", &said);
    let said = round(host).unwrap_or_else(|why| why);
    host.storage_set("round", &said);
    let said = command(host).unwrap_or_else(|why| why);
    host.storage_set("commands", &said);
    HookAction::Continue
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    timer: on_timer,
}
