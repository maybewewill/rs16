//! What the classes of plugins (tasks and so on) have in common: their state, the functions of
//! plugins they call back, and when a map, a player or a plugin goes.

use super::super::*;
use super::{
    Call, camera, control, data, huds, looks, menus, modes, past, player_class, props, shop, skins,
    tasks, zones,
};
use crate::live::{LiveError, LiveValue};
use crate::runtime::{CALL_DROP, CALL_LAST};
use cs_mod_api::{AdminFlags, TeamKind};
use glam::Vec3;

#[derive(Default)]
pub(in crate::server_host) struct Classes {
    pub control: control::Control,
    pub data: data::Data,
    pub past: past::Past,
    pub(super) pauses: super::pauses::Pauses,
    pub(super) hits: super::hits::Hits,
    pub(in crate::server_host) game_name: super::server::GameName,
    pub huds: huds::Huds,
    pub looks: looks::Looks,
    pub menus: menus::Menus,
    pub(super) covered_menus: Vec<super::open_menu::Told>,
    pub(super) listed: Option<super::files::Listed>,
    pub modes: modes::Modes,
    pub player_classes: player_class::PlayerClasses,
    pub cameras: camera::Cameras,
    pub props: props::Props,
    pub shops: shop::Shops,
    pub skins: skins::Skins,
    pub tasks: tasks::Tasks,
    /// Entities that go with their plugin.
    tied: Vec<(String, EdictId)>,
    /// Those of plugins that are gone.
    orphans: Vec<EdictId>,
    pub zones: zones::Zones,
    /// Functions that will not be called again; the plugins do not know it yet.
    unused: Vec<(String, i32)>,
    /// The plugin whose calls from its loading are being done.
    loading: Option<String>,
    /// Nothing here is for a game: see [`super::trial`].
    pub trial: bool,
    pub(super) commands: super::commands::PluginCommands,
    pub(super) weapons: super::custom::Listeners,
    pub(in crate::server_host) asks: super::asks::Asks,
}

impl Classes {
    /// The plugin is gone, stopped or loaded anew: nothing of it stays.
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.commands.forget_mod(mod_id);
        self.weapons.forget_mod(mod_id);
        self.control.forget_mod(mod_id);
        self.asks.forget_mod(mod_id);
        self.data.forget_mod(mod_id);
        self.past.forget_mod(mod_id);
        self.pauses.forget_mod(mod_id);
        self.hits.forget_mod(mod_id);
        self.game_name.forget_mod(mod_id);
        self.huds.forget_mod(mod_id);
        self.skins.forget_mod(mod_id);
        self.looks.all_changed();
        self.modes.forget_mod(mod_id);
        self.player_classes.forget_mod(mod_id);
        self.cameras.forget_mod(mod_id);
        self.props.forget_mod(mod_id);
        self.shops.forget_mod(mod_id);
        self.tasks.forget_mod(mod_id);
        self.zones.forget_mod(mod_id);
        self.unused.retain(|(owner, _)| owner != mod_id);
        let of_it = |(owner, id): &mut (String, EdictId)| (owner == mod_id).then_some(*id);
        self.orphans.extend(self.tied.iter_mut().filter_map(of_it));
        self.tied.retain(|(owner, _)| owner != mod_id);
    }

    /// The entity goes when the plugin goes, whatever ends it.
    pub fn tie(&mut self, mod_id: &str, id: EdictId, eng: &EngineApi<'_>) {
        // Now and then those that are gone for good are left out.
        if self.tied.len() >= 256 && self.tied.len().is_power_of_two() {
            self.tied
                .retain(|(_, id)| eng.ent(*id).is_some() || eng.may_come_back(*id));
        }
        self.tied.push((mod_id.to_string(), id));
    }

    pub fn client_left(&mut self, slot: u8) {
        self.control.client_left(slot);
        self.data.client_left(slot);
        let asked = self.asks.client_left(slot);
        self.unused.extend(asked);
        self.huds.client_left(slot);
        self.looks.client_left(slot);
        self.cameras.client_left(slot);
        self.menus.client_left(slot);
        self.modes.client_left(slot);
        self.player_classes.client_left(slot);
        self.shops.client_left(slot);
        let ended = self.tasks.client_left(slot);
        self.unused.extend(ended);
    }

    pub fn map_end(&mut self, now: f64) {
        self.tied.clear();
        self.orphans.clear();
        self.control.map_end();
        self.huds.map_end();
        self.looks.map_end();
        self.menus.map_end();
        self.zones.map_end();
        self.modes.map_end();
        self.player_classes.map_end();
        self.cameras.map_end();
        self.props.map_end();
        self.shops.map_end();
        let ended = self.tasks.map_end(now);
        self.unused.extend(ended);
    }

    /// The time of the game is an earlier one.
    pub fn went_back(&mut self, now: f64) {
        self.looks.all_changed();
        self.zones.went_back(now);
        self.player_classes.went_back();
        self.modes.went_back();
    }

    pub fn map_start(&mut self, now: f64) {
        self.modes.map_start();
        self.tasks.map_start(now);
    }

    /// Whether a plugin changes what players look like.
    pub fn has_looks(&self) -> bool {
        self.skins.in_use() || self.player_classes.in_use()
    }

    /// The plugin that has this command for the chat.
    pub fn command_owner(&self, command: &str) -> Option<&str> {
        let skins = self.skins.owner_of(command);
        let shops = || self.shops.owner_of(command);
        let classes = || self.player_classes.owner_of(command);
        skins.or_else(shops).or_else(classes)
    }

    pub fn free_command(&self, command: &str) -> Result<(), LiveError> {
        match self.command_owner(command) {
            None => Ok(()),
            Some(owner) => Err(LiveError::value(format!(
                "the command {command} belongs to the plugin `{owner}`"
            ))),
        }
    }

    /// The function `cb` of a plugin is not needed any more.
    pub fn unused(&mut self, mod_id: &str, cb: i32) {
        self.unused.push((mod_id.to_string(), cb));
    }

    pub fn set_loading(&mut self, mod_id: Option<&str>) {
        self.loading = mod_id.map(str::to_string);
    }

    /// Whether `mod_id` asks for this while it is loaded. Then it is for every map.
    pub fn is_loading(&self, mod_id: &str) -> bool {
        self.loading.as_deref() == Some(mod_id)
    }
}

/// Before the plugins hear of a new round.
pub(in crate::server_host) fn round_starts(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
) {
    modes::round_starts(core_arc, g, eng);
    props::round_starts(core_arc, g, eng);
    lock(core_arc).classes.shops.round_start();
}

/// Once per frame.
pub(in crate::server_host) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    super::pauses::tick(core_arc, game.as_deref_mut(), eng);
    control::tick(core_arc, eng);
    past::tick(core_arc, eng);
    super::open_menu::tick(core_arc, game.as_deref_mut(), eng);
    menus::tick(core_arc, game.as_deref_mut(), eng);
    tasks::tick(core_arc, game.as_deref_mut(), eng);
    super::asks::tick(core_arc, game.as_deref_mut(), eng);
    super::custom::tick(core_arc, game.as_deref_mut(), eng);
    modes::tick(core_arc, game.as_deref_mut(), eng);
    player_class::tick(core_arc, game.as_deref_mut(), eng);
    looks::tick(core_arc, game.as_deref_mut(), eng);
    props::tick(core_arc, game.as_deref_mut(), eng);
    camera::tick(core_arc, game.as_deref_mut(), eng);
    zones::tick(core_arc, game.as_deref_mut(), eng);
    huds::tick(core_arc, game.as_deref_mut(), eng);
    let (unused, orphans) = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let classes = &mut core.classes;
        (
            std::mem::take(&mut classes.unused),
            std::mem::take(&mut classes.orphans),
        )
    };
    for id in orphans {
        if eng.ent(id).is_some() {
            remove_entity(core_arc, game.as_deref_mut(), eng, id);
        }
    }
    if unused.is_empty() {
        return;
    }
    let mut plugins = Plugins::new(core_arc, game, eng);
    for (mod_id, cb) in unused {
        plugins.call_with(&mod_id, cb, CALL_DROP, &[]);
    }
}

pub(super) fn lock(
    core: &Arc<Mutex<ServerModHostCore>>,
) -> std::sync::MutexGuard<'_, ServerModHostCore> {
    core.lock().unwrap_or_else(|e| e.into_inner())
}

/// Calls functions that plugins gave to live calls.
pub(super) struct Plugins<'a, 'e> {
    core: &'a Arc<Mutex<ServerModHostCore>>,
    game: Option<&'a mut GameState>,
    eng: &'a mut EngineApi<'e>,
    snapshot: Arc<EngineSnapshot>,
}

impl<'a, 'e> Plugins<'a, 'e> {
    pub fn new(
        core: &'a Arc<Mutex<ServerModHostCore>>,
        game: Option<&'a mut GameState>,
        eng: &'a mut EngineApi<'e>,
    ) -> Self {
        let services = {
            let core = core.lock().unwrap_or_else(|e| e.into_inner());
            core.services.clone()
        };
        let snapshot = take_snapshot(core, game.as_deref(), eng, &services);
        Self {
            core,
            game,
            eng,
            snapshot,
        }
    }

    pub fn has_entity(&self, id: EdictId) -> bool {
        self.eng.ent(id).is_some()
    }

    pub fn telling_hit(&mut self, yes: bool) {
        if let Some(g) = self.game.as_deref_mut() {
            g.custom_weapons.telling_hit = yes;
        }
    }

    /// Nothing when the plugin is gone or its function has failed.
    /// `last`: the plugin will not be asked for this function again.
    pub fn call(
        &mut self,
        mod_id: &str,
        cb: i32,
        last: bool,
        args: &[LiveValue],
    ) -> Option<LiveValue> {
        self.call_with(mod_id, cb, if last { CALL_LAST } else { 0 }, args)
    }

    fn call_with(
        &mut self,
        mod_id: &str,
        cb_id: i32,
        flags: i32,
        args: &[LiveValue],
    ) -> Option<LiveValue> {
        let mut event = ActiveEvent::default();
        args.iter().for_each(|x| x.encode(&mut event.payload));
        let done = run_callback(
            self.core,
            self.game.as_deref_mut(),
            self.eng,
            &mut self.snapshot,
            mod_id,
            InvocationTrigger::Callback { cb_id, flags },
            &event,
            |i, ctx| i.call_back(cb_id, flags, ctx),
        );
        done.filter(|done| !done.failed).map(|done| done.answer)
    }
}

/// A player as an argument for a plugin.
pub(super) fn player_value(slot: u8) -> LiveValue {
    LiveValue::Entity(i64::from(slot) + 1)
}

impl Call<'_, '_> {
    /// What the classes keep, for this one call.
    pub(super) fn classes<R>(&self, f: impl FnOnce(&mut Classes) -> R) -> R {
        f(&mut self.core.lock().unwrap_or_else(|e| e.into_inner()).classes)
    }

    /// The number of a function of the plugin.
    pub(super) fn func(&self, at: usize) -> Result<i32, LiveError> {
        let id = i32::try_from(self.int(at).unwrap_or(0)).unwrap_or(0);
        match id > 0 {
            true => Ok(id),
            false => Err(self.wrong(at, "a function")),
        }
    }

    /// Yes or no; no when it is left out.
    pub(super) fn yes(&self, at: usize) -> Result<bool, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(false),
            _ => Ok(self.int(at)? != 0),
        }
    }

    /// A number, or `usual` when it is left out.
    pub(super) fn number_or(&self, at: usize, usual: f32) -> Result<f32, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(usual),
            _ => self.float(at),
        }
    }

    /// Red, green and blue, or `usual` when it is left out.
    pub(super) fn color(&self, at: usize, usual: [u8; 3]) -> Result<[u8; 3], LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(usual);
        }
        let color = self.vec3(at).unwrap_or(Vec3::NAN);
        match color.cmpge(Vec3::ZERO).all() && color.cmple(Vec3::splat(255.0)).all() {
            true => Ok(color.to_array().map(|x| x as u8)),
            false => Err(self.wrong(at, "a color of three numbers from 0 to 255")),
        }
    }

    /// A command for the chat: one word.
    pub(super) fn command(&self, at: usize) -> Result<String, LiveError> {
        let text = self.text(at)?.to_lowercase();
        let good = |c: char| !c.is_whitespace() && !c.is_control() && c != '"';
        match (1..=32).contains(&text.len()) && text.chars().all(good) {
            true => Ok(text),
            false => Err(self.wrong(at, "one word for the chat, like \"/skins\"")),
        }
    }

    /// One of the two teams that play as [`TeamKind::parse`] knows it, or nothing for both.
    pub(super) fn team(&self, at: usize) -> Result<Option<Team>, LiveError> {
        let team = match self.arg(at) {
            LiveValue::None => return Ok(None),
            LiveValue::Int(number @ 1..=2) => Some(TeamKind::from_i32(*number as i32)),
            LiveValue::Text(name) => TeamKind::parse(name),
            _ => None,
        };
        match team {
            Some(TeamKind::Terrorist) => Ok(Some(Team::Terrorist)),
            Some(TeamKind::Ct) => Ok(Some(Team::Ct)),
            _ => Err(self.wrong(at, "\"t\" or \"ct\", or a team's number 1 or 2")),
        }
    }

    /// Letters of admin flags, or nothing for everybody.
    pub(super) fn access(&self, at: usize) -> Result<AdminFlags, LiveError> {
        if *self.arg(at) == LiveValue::None {
            return Ok(AdminFlags::from_bits(0));
        }
        let flags = self.text(at)?;
        match !flags.is_empty() && flags.bytes().all(|b| b.is_ascii_lowercase()) {
            true => Ok(AdminFlags::parse_str(&flags)),
            false => Err(self.wrong(at, "letters of admin flags, like \"t\"")),
        }
    }

    /// The slot of a player who is in the game, or nobody.
    pub(super) fn player_or_none(&self, at: usize) -> Result<Option<u8>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.player(at).map(Some),
        }
    }

    /// The slot of a player who is in the game.
    pub(super) fn player(&self, at: usize) -> Result<u8, LiveError> {
        let id = self.entity(at)?;
        let slot = u8::try_from(i32::from(id.index) - 1).ok();
        // Who is just joining counts, too: the hook `client_put_in_server` is a good place to
        // begin with a player.
        let here = |s: u8| self.eng.is_client_active(s) || !self.eng.client_auth_id(s).is_empty();
        match slot.filter(|s| *s < self.eng.max_clients() && here(*s)) {
            Some(slot) => Ok(slot),
            None => Err(self.wrong(at, "a player who is in the game")),
        }
    }
}
