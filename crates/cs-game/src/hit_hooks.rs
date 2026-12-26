//! What plugins hear of bullets on their way and of damage to everything that is not a player.
//! Nothing here is worked out while no plugin listens.

use cs_engine::{EdictId, EngineApi, EntTrace};
use cs_mod_api::{HookAction, HookId, HookPhase};
use glam::Vec3;

use crate::GameState;
use crate::mod_hooks::fire_hook;

/// How often one bullet may be sent elsewhere: two portals must not hold it for ever.
pub(crate) const MAX_TURNS: u32 = 8;

/// A hit of a bullet, before it does anything.
#[derive(Debug, Clone, Copy)]
pub struct BulletHit {
    pub shooter: EdictId,
    pub weapon_id: u8,
    /// With what the distance took away.
    pub damage: f32,
    /// Where this piece of its way began: the gun, behind a wall, or where a plugin sent it.
    pub start: Vec3,
    pub end: Vec3,
    pub normal: Vec3,
    pub hit: EdictId,
    pub hitgroup: i32,
}

/// What becomes of the bullet.
pub(crate) enum Way {
    /// It hits, as without plugins.
    Hits,
    /// It is gone.
    Ends,
    /// It goes on from here in this direction, with the distance it has left.
    From(Vec3, Vec3),
}

pub(crate) fn listens(g: &GameState, hook: HookId) -> bool {
    g.hook_sink.as_ref().is_some_and(|sink| sink.listens(hook))
}

/// Asks the plugins about a bullet that hit something.
pub(crate) fn bullet(g: &mut GameState, eng: &mut EngineApi<'_>, hit: &BulletHit) -> Way {
    // A plugin may fire bullets of its own in the hook.
    let outer = g.bullet_turn.replace(None);
    let action = fire_hook(g, eng, |sink, g, eng| sink.on_bullet(g, eng, hit));
    let turn = std::mem::replace(&mut g.bullet_turn, outer);
    match (action, turn.flatten()) {
        (HookAction::Supercede, _) => Way::Ends,
        (_, Some((from, dir))) => Way::From(from, dir),
        _ => Way::Hits,
    }
}

impl GameState {
    /// Sends the bullet that the hook `bullet` is about elsewhere. False when there is none.
    pub fn redirect_bullet(&mut self, from: Vec3, dir: Vec3) -> bool {
        let asked = self.bullet_turn.is_some();
        if asked {
            self.bullet_turn = Some(Some((from, dir)));
        }
        asked
    }
}

/// Damage to an entity that is not a player.
#[derive(Debug, Clone, Copy)]
pub struct EntityDamage {
    pub entity: EdictId,
    pub inflictor: Option<EdictId>,
    pub attacker: Option<EdictId>,
    pub bits: u32,
    /// Whether the game hurts such an entity at all.
    pub hurts: bool,
}

/// Tells the plugins of damage; false when they stop it.
pub(crate) fn entity_damage(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    phase: HookPhase,
    event: &EntityDamage,
    damage: &mut f32,
) -> bool {
    let action = fire_hook(g, eng, |sink, g, eng| {
        sink.on_entity_take_damage(g, eng, phase, event, damage)
    });
    phase == HookPhase::Post || action != HookAction::Supercede
}

/// A shot, a stab or a blast at an entity that the game does not hurt.
pub(crate) fn unhurt(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    entity: EdictId,
    inflictor: Option<EdictId>,
    attacker: Option<EdictId>,
    mut damage: f32,
    bits: u32,
) {
    if entity == eng.world() || !listens(g, HookId::EntityTakeDamage) {
        return;
    }
    let event = EntityDamage {
        entity,
        inflictor,
        attacker,
        bits,
        hurts: false,
    };
    entity_damage(g, eng, HookPhase::Pre, &event, &mut damage);
}

/// One pellet or tank bullet on its way through what plugins make of it.
pub(crate) struct Pellet {
    pub shooter: EdictId,
    pub weapon_id: u8,
    /// The damage of every hit; 0 for buckshot, which loses it over the distance.
    pub damage: i32,
    pub src: Vec3,
    pub dir: Vec3,
    pub distance: f32,
}

/// The last trace of a pellet.
pub(crate) struct Landed {
    pub tr: EntTrace,
    pub src: Vec3,
    pub dir: Vec3,
    /// How long the last piece of the way could have been.
    pub distance: f32,
    /// The part of the whole distance that is behind it.
    pub fraction: f32,
    /// A plugin ended it.
    pub gone: bool,
}

pub(crate) fn fly(g: &mut GameState, eng: &mut EngineApi<'_>, pellet: &Pellet) -> Landed {
    let trace = |eng: &EngineApi<'_>, src: Vec3, dir: Vec3, distance: f32| {
        let skip = Some(pellet.shooter);
        eng.trace_line(
            src,
            src + dir * distance,
            cs_engine::MoveFilter::Normal,
            skip,
        )
    };
    let tr = trace(eng, pellet.src, pellet.dir, pellet.distance);
    let mut at = Landed {
        fraction: tr.trace.fraction,
        tr,
        src: pellet.src,
        dir: pellet.dir,
        distance: pellet.distance,
        gone: false,
    };
    for _ in 0..MAX_TURNS {
        if at.tr.trace.fraction == 1.0 || !listens(g, HookId::Bullet) {
            break;
        }
        let damage = match pellet.damage {
            0 => ((1.0 - at.fraction) * 20.0).trunc(),
            damage => damage as f32,
        };
        let hit = BulletHit {
            shooter: pellet.shooter,
            weapon_id: pellet.weapon_id,
            damage,
            start: at.src,
            end: at.tr.trace.end_pos,
            normal: at.tr.trace.plane_normal,
            hit: at.tr.ent.unwrap_or_else(|| eng.world()),
            hitgroup: at.tr.trace.hitgroup,
        };
        match bullet(g, eng, &hit) {
            Way::Hits => break,
            Way::Ends => {
                at.gone = true;
                break;
            }
            Way::From(src, dir) => {
                (at.src, at.dir) = (src, dir);
                at.distance -= at.tr.trace.fraction * at.distance;
                at.tr = trace(eng, src, dir, at.distance);
                let left = (1.0 - at.tr.trace.fraction) * at.distance;
                at.fraction = 1.0 - left / pellet.distance;
            }
        }
    }
    at
}
