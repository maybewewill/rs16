//! What plugins do with entities: make, spawn, touch and change them. The natives of AMX Mod X
//! and the functions of native plugins both end here, and both see the same memory of what no
//! part of the game keeps.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use cs_engine::consts::{EF_NODRAW, FL_KILLME, SOLID_BBOX, SOLID_NOT};
use cs_engine::{EdictId, EngineApi, EntVars};
use glam::Vec3;

use crate::natives::AmxxCsHooks;

pub use crate::entvars::{Value, Var, field, get, set};

/// What plugins know about entities beside the engine.
#[derive(Debug, Default)]
pub struct EntityMemory {
    /// Entities plugins made and have not spawned yet: class and keys.
    pub(crate) created: HashMap<EdictId, (String, Vec<(String, String)>)>,
    /// Fields only plugins use, with the entity they were set on.
    pub(crate) vars: HashMap<(u16, Var), (EdictId, Value)>,
    /// Which plugin made an entity.
    makers: HashMap<EdictId, String>,
}

/// One for all plugins of a server.
pub type SharedEntityMemory = Arc<Mutex<EntityMemory>>;

pub(crate) fn lock(memory: &SharedEntityMemory) -> MutexGuard<'_, EntityMemory> {
    memory.lock().unwrap_or_else(|e| e.into_inner())
}

/// At the end of a map.
pub fn forget(memory: &SharedEntityMemory) {
    *lock(memory) = EntityMemory::default();
}

/// How the names of the classes begin that players pick up, throw or lead.
const GAME_CLASSES: &[&str] = &["weapon", "item_", "armoury", "grenade", "hostage"];

/// Makes an entity for the plugin `maker` and remembers it until it is spawned; `None` when there
/// is no room.
pub fn create(
    eng: &mut EngineApi<'_>,
    memory: &SharedEntityMemory,
    class: &str,
    maker: &str,
) -> Option<EdictId> {
    let id = eng.create_entity(class)?;
    // When the game goes back in time a plugin does not: what it made to show something stays,
    // what it gave to the game goes back with it.
    if !GAME_CLASSES.iter().any(|start| class.starts_with(start)) {
        eng.keep_out_of_past(id);
    }
    let keys = vec![("classname".to_string(), class.to_string())];
    let mut memory = lock(memory);
    memory.created.retain(|&old, _| eng.ent(old).is_some());
    memory.created.insert(id, (class.to_string(), keys));
    let known = |id| eng.ent(id).is_some() || eng.may_come_back(id);
    memory.makers.retain(|&old, _| known(old));
    memory.makers.insert(id, maker.to_string());
    Some(id)
}

/// The plugin that made this entity.
pub fn maker(memory: &SharedEntityMemory, id: EdictId) -> Option<String> {
    let maker = lock(memory).makers.get(&id).cloned();
    maker.filter(|name| !name.is_empty())
}

/// `pfnKeyValue`: a key of an entity that is not spawned yet.
pub fn key_value(
    eng: &mut EngineApi<'_>,
    memory: &SharedEntityMemory,
    id: EdictId,
    key: &str,
    value: &str,
) {
    let pair = (key.to_string(), value.to_string());
    eng.apply_map_keys(id, std::slice::from_ref(&pair));
    if let Some((_, keys)) = lock(memory).created.get_mut(&id) {
        keys.push(pair);
    }
}

/// `pfnSpawn` of an entity that is no player. The game runs its own spawn once, for what a plugin
/// has created; any other entity is only put into the world.
pub fn spawn(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    memory: &SharedEntityMemory,
    id: EdictId,
) -> bool {
    let made = {
        let created = &mut lock(memory).created;
        let class = created.get(&id).map(|(class, _)| class);
        let known = class.is_some_and(|class| hooks.knows_class(class));
        known.then(|| created.remove(&id)).flatten()
    };
    let Some((class, keys)) = made else {
        eng.link_entity(id, false);
        return true;
    };
    let ok = hooks.spawn_created(id, eng, &class, &keys);
    if !ok {
        eng.remove_entity(id);
    }
    ok
}

/// `other` touches `touched`.
pub fn touch(
    eng: &mut EngineApi<'_>,
    hooks: &mut dyn AmxxCsHooks,
    touched: EdictId,
    other: EdictId,
) -> bool {
    let Some((slot, item)) = falling_weapon(eng, touched, other) else {
        return hooks.entity_touch(touched, other, eng);
    };
    let given = hooks.give_item(slot, eng, &item);
    if given && let Some(v) = eng.ent_mut(touched) {
        // `fm_give_item` reads `pev_solid` next, so the entity goes later.
        v.solid = SOLID_NOT;
        v.effects |= EF_NODRAW;
        v.flags |= FL_KILLME;
    }
    given
}

/// Whether `point` lies within what this entity sees at once. Without `height` it may be far above
/// or below.
pub fn in_view_cone(v: &EntVars, point: Vec3, height: bool) -> bool {
    // Without the height it is the way the body stands, as in the engine module.
    let angles = if height { v.v_angle } else { v.angles };
    let (mut forward, ..) = cs_pm::pm::math::angle_vectors(angles);
    let mut to = point - (v.origin + v.view_ofs);
    if !height {
        (forward.z, to.z) = (0.0, 0.0);
    }
    to.normalize_or_zero().dot(forward) >= (v.fov.to_radians() / 2.0).cos()
}

/// The game gives a weapon only once it lies on the ground. `fm_give_item` lets the player touch
/// it right after its spawn.
fn falling_weapon(eng: &EngineApi<'_>, touched: EdictId, other: EdictId) -> Option<(u8, String)> {
    let player = (1..=u16::from(eng.max_clients())).contains(&other.index);
    let v = eng.ent(touched)?;
    let falling = player && v.solid == SOLID_BBOX && v.classname.starts_with("weapon_");
    falling.then(|| ((other.index - 1) as u8, v.classname.clone()))
}
