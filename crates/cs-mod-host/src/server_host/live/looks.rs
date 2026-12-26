//! What players look like: the one place that puts models of the classes on. It only takes off
//! what it has put on itself, so another plugin can set a model, too.

use super::super::*;
use super::{player_class, skins};
use crate::own_models;
use cs_game::weapons::WeaponId;

/// The usual models for the weapon in the hands.
const NOTHING: (Option<u16>, Option<u16>) = (None, None);

/// The weapon in the hands with the models the game gave it.
struct Held {
    weapon: u8,
    view: u16,
    hand: u16,
}

#[derive(Default)]
pub(in crate::server_host) struct Looks {
    /// The player models that are set from here.
    models: BTreeMap<u8, String>,
    held: BTreeMap<u8, Held>,
    /// Whose look has to be put on again; `all` for everybody.
    changed: BTreeSet<u8>,
    all: bool,
}

impl Looks {
    pub fn changed(&mut self, slot: u8) {
        self.changed.insert(slot);
    }

    pub fn all_changed(&mut self) {
        self.all = true;
    }

    pub fn client_left(&mut self, slot: u8) {
        self.models.remove(&slot);
        self.held.remove(&slot);
        self.changed.remove(&slot);
    }

    pub fn map_end(&mut self) {
        *self = Self::default();
    }
}

/// Puts on what was chosen since the last frame.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let looks = &mut core.classes.looks;
    if !looks.all && looks.changed.is_empty() {
        return;
    }
    let mut changed = std::mem::take(&mut looks.changed);
    if std::mem::take(&mut looks.all) {
        changed.extend(0..eng.max_clients());
    }
    let Some(game) = game else {
        return;
    };
    for slot in changed {
        put_on(&mut core, game, eng, slot);
    }
}

fn put_on(core: &mut ServerModHostCore, g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) {
    if eng.is_client_active(slot) {
        dress(core, g, eng, slot);
        hold(core, g, eng, slot);
    }
}

/// The model of the player themselves.
fn dress(core: &mut ServerModHostCore, g: &mut GameState, eng: &mut EngineApi<'_>, slot: u8) {
    // The class of the player goes before what they chose.
    let class = core.classes.player_classes.model_of(slot);
    let class = class.filter(|m| skins::there(eng, &own_models::player_file(m)).is_some());
    let wanted = class.or_else(|| skins::model_of(core, g, eng, slot));
    let models = &mut core.classes.looks.models;
    let old = models.get(&slot);
    if old == wanted.as_ref() {
        return;
    }
    let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    let has = player.and_then(|p| p.custom_model.as_ref());
    match wanted {
        Some(model) => {
            cs_hooks::set_player_model(g, eng, slot, &model);
            models.insert(slot, model);
        }
        None => {
            // Somebody else may have set another one meanwhile.
            if has == old {
                cs_hooks::reset_player_model(g, eng, slot);
            }
            models.remove(&slot);
        }
    }
}

/// The folder of the model that a plugin puts on a player itself. The players get the zombie of the
/// server when a map starts: for one that runs already it is too late, and `None`.
pub(in crate::server_host) fn model_to_wear(
    core: &Arc<Mutex<ServerModHostCore>>,
    eng: &mut EngineApi<'_>,
    mod_id: &str,
    name: &str,
) -> Option<String> {
    let folder = own_models::folder(eng, name);
    let file = own_models::player_file(folder);
    // Every other model is a file that the plugin offers itself.
    if folder == name || skins::there(eng, &file).is_some() {
        return Some(folder.to_string());
    }
    let wanted = (mod_id.to_string(), PluginFile::Model(file.clone()));
    {
        let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
        if core.init_files.contains(&wanted) {
            return None;
        }
        core.init_files.push(wanted);
    }
    if !eng.file_missing(&file) && eng.precache_model(&file).is_ok() {
        return Some(folder.to_string());
    }
    warn!("[{mod_id}] the players do not have the model `{name}` yet: it comes with the next map");
    None
}

/// The models of the weapon in the hands.
fn hold(core: &mut ServerModHostCore, g: &GameState, eng: &mut EngineApi<'_>, slot: u8) {
    let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
    // With a shield the hands have other models, which belong together.
    let Some(id) = player
        .filter(|p| !p.owns_shield)
        .and_then(|p| p.active_item())
    else {
        return;
    };
    let edict = eng.client_edict(slot);
    let Some((view, hand)) = eng.ent(edict).map(|v| (v.viewmodel, v.weaponmodel)) else {
        return;
    };
    // The hands are empty, after a grenade for instance.
    if view == 0 && hand == 0 {
        return;
    }
    let mut wanted = match skins::weapon_name(id) {
        Some(name) => skins::weapon_of(core, g, eng, slot, name),
        None => NOTHING,
    };
    if id == WeaponId::Knife {
        let classes = &core.classes.player_classes;
        wanted.0 = skins::there(eng, classes.knife_of(slot, eng)).or(wanted.0);
        if classes.has_claws(slot, eng) {
            wanted.1 = Some(0);
        }
    }
    let held = &mut core.classes.looks.held;
    let weapon = id as i32 as u8;
    let usual = held.get(&slot).filter(|h| h.weapon == weapon);
    if wanted == NOTHING && usual.is_none() {
        return;
    }
    let (view, hand) = usual.map_or((view, hand), |h| (h.view, h.hand));
    held.insert(slot, Held { weapon, view, hand });
    if let Some(v) = eng.ent_mut(edict) {
        v.viewmodel = wanted.0.unwrap_or(view);
        v.weaponmodel = wanted.1.unwrap_or(hand);
    }
}

/// A player has spawned, perhaps in another team.
pub(in crate::server_host) fn spawned(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    player_class::spawned(core_arc, g, eng, slot);
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    core.classes.huds.spawned(slot, eng.clock());
    if core.classes.has_looks() {
        put_on(&mut core, g, eng, slot);
    }
}

/// The game has put a weapon into the hands, with its usual models.
pub(in crate::server_host) fn deployed(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    if core.classes.has_looks() {
        core.classes.looks.held.remove(&slot);
        hold(&mut core, g, eng, slot);
    }
}

/// A weapon lies on the ground, with its usual model.
pub(in crate::server_host) fn box_dropped(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &GameState,
    eng: &mut EngineApi<'_>,
    ent: EdictId,
    (owner, weapon): (Option<u8>, u8),
) {
    let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    if !core.classes.skins.in_use() {
        return;
    }
    let name = WeaponId::from_i32(weapon.into()).and_then(skins::weapon_name);
    let model = owner.zip(name);
    let model = model.and_then(|(slot, name)| skins::dropped_of(&core, g, eng, slot, name));
    if let Some(model) = model {
        let _ = eng.set_model(ent, &model);
    }
}
