//! {{name}}: /medkit throws a medkit; who walks over it is healed.

use cs_mod_sdk::live::Answer;
use cs_mod_sdk::{Entity, HookAction, HookId, HookPhase, HostBridge, Player, vfx};

cs_mod_sdk::cs16_wasm_host_bridge!();

/// Every player has these two files.
const MODEL: &str = "models/w_medkit.mdl";
const SOUND: &str = "items/smallmedkit1.wav";
const HEALS: f32 = 25.0;
/// Seconds.
const LASTS: f32 = 30.0;

pub fn init(host: &mut impl HostBridge) -> i32 {
    // Files have to be named before the map starts.
    host.precache_model(MODEL);
    host.precache_sound(SOUND);
    host.hook_register(HookId::PlayerSay, HookPhase::Pre, 0);
    host.hook_register(HookId::Touch, HookPhase::Pre, 0);
    host.hook_register(HookId::Think, HookPhase::Pre, 0);
    0
}

pub fn on_say(host: &mut impl HostBridge) -> HookAction {
    let player = Player::new(host.hook_arg_i32(0) as u8);
    if host.hook_arg_str(0).as_deref() != Some("/medkit") {
        return HookAction::Continue;
    }
    if player.is_alive(host)
        && let Err(why) = throw(host, player)
    {
        player.say(host, &why);
    }
    HookAction::Supercede // the others do not see the command
}

fn throw(host: &mut impl HostBridge, player: Player) -> Answer<()> {
    let body = Entity::at(host, player.edict_index())?.ok_or("nobody is there")?;
    let kit = Entity::create(host, "info_target")?.ok_or("another plugin forbids it")?;
    kit.set(host, "classname", "medkit")?;
    kit.set(host, "model", MODEL)?;
    kit.set_size(host, [-12.0, -12.0, 0.0], [12.0, 12.0, 12.0])?;
    kit.set(host, "solid", 1)?; // one walks through it, and the hook `Touch` is called
    kit.set(host, "movetype", 6)?; // it flies, falls and lies on the floor
    let [_, yaw, _]: [f32; 3] = body.get(host, "v_angle")?;
    let (sin, cos) = yaw.to_radians().sin_cos();
    let [x, y, z]: [f32; 3] = body.get(host, "origin")?;
    // Not in the hands of who throws it.
    kit.set(host, "origin", [x + cos * 48.0, y + sin * 48.0, z])?;
    kit.set(host, "velocity", [cos * 300.0, sin * 300.0, 200.0])?;
    let now = host.time_ms() as f32 / 1000.0;
    kit.set(host, "nextthink", now + LASTS)
}

/// The medkit that a hook is about, if it is one.
fn medkit(host: &mut impl HostBridge) -> Answer<Option<Entity>> {
    let number = host.hook_arg_i32(0) as u16;
    if host.ent_classname(number).as_deref() != Some("medkit") {
        return Ok(None);
    }
    Entity::at(host, number)
}

pub fn touched(host: &mut impl HostBridge) -> HookAction {
    let _ = heal(host);
    HookAction::Continue
}

fn heal(host: &mut impl HostBridge) -> Answer<()> {
    let slot = host.hook_arg_i32(1) - 1;
    let Some(kit) = medkit(host)? else {
        return Ok(());
    };
    if !(0..32).contains(&slot) {
        return Ok(());
    }
    let player = Player::new(slot as u8);
    let health = player.health(host);
    if !player.is_alive(host) || health >= 100.0 {
        return Ok(());
    }
    player.set_health(host, (health + HEALS).min(100.0));
    host.emit_sound(player.edict_index(), 0, SOUND, 1.0);
    let origin = kit.get(host, "origin")?;
    vfx::shockwave_ring(host, origin, 80.0, [0, 255, 80, 255], 4, 6, None);
    kit.remove(host)
}

pub fn too_old(host: &mut impl HostBridge) -> HookAction {
    match medkit(host) {
        Ok(Some(kit)) => {
            let _ = kit.remove(host);
            HookAction::Handled
        }
        _ => HookAction::Continue,
    }
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [
        (HookId::PlayerSay, HookPhase::Pre) => on_say,
        (HookId::Touch, HookPhase::Pre) => touched,
        (HookId::Think, HookPhase::Pre) => too_old,
    ],
}
