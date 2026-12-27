//! The functions behind the live calls of plugins, one file per topic. A new function is one line in
//! `FUNCTIONS` of its topic and a method of [`Call`] beside it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;

use cs_amxx::entities::SharedEntityMemory;
use cs_mod_api::Permission;
use glam::Vec3;

use super::*;
use crate::live::{LiveError, LiveHost, LiveValue};
use crate::natives::entity_handle;

mod acts;
mod asks;
mod bots;
mod camera;
mod classes;
mod clients;
mod clock;
mod commands;
mod control;
mod custom;
mod cvars;
mod data;
mod entities;
pub(super) mod fields;
mod files;
mod hashes;
mod hits;
mod huds;
mod items;
mod loads;
mod looking;
mod looks;
pub(super) mod map;
mod menus;
pub(super) mod messages;
mod modes;
mod open_menu;
mod past;
mod pauses;
mod places;
mod player_class;
mod plugins;
mod props;
mod round;
mod server;
mod shop;
mod skins;
mod sounds;
mod stats;
mod tasks;
mod things;
pub(super) mod trial;
mod vaults;
mod view;
mod voice;
mod weapons;
mod zones;

pub(super) use clients::PlayerTracks;
pub(super) use cvars::PluginCvars;

const TOPICS: &[&[Function]] = &[
    acts::FUNCTIONS,
    asks::FUNCTIONS,
    bots::FUNCTIONS,
    clients::READS,
    camera::FUNCTIONS,
    clients::FUNCTIONS,
    clock::FUNCTIONS,
    commands::FUNCTIONS,
    custom::FUNCTIONS,
    control::FUNCTIONS,
    cvars::FUNCTIONS,
    data::FUNCTIONS,
    entities::FUNCTIONS,
    fields::FUNCTIONS,
    files::FUNCTIONS,
    hashes::FUNCTIONS,
    hashes::READS,
    map::FUNCTIONS,
    hits::FUNCTIONS,
    huds::FUNCTIONS,
    items::FUNCTIONS,
    loads::FUNCTIONS,
    looking::FUNCTIONS,
    messages::FUNCTIONS,
    modes::FUNCTIONS,
    open_menu::FUNCTIONS,
    past::FUNCTIONS,
    pauses::FUNCTIONS,
    places::FUNCTIONS,
    player_class::FUNCTIONS,
    plugins::FUNCTIONS,
    props::FUNCTIONS,
    round::FUNCTIONS,
    server::FUNCTIONS,
    server::READS,
    shop::FUNCTIONS,
    stats::FUNCTIONS,
    stats::READS,
    skins::FUNCTIONS,
    sounds::FUNCTIONS,
    tasks::FUNCTIONS,
    things::READS,
    things::FUNCTIONS,
    vaults::FUNCTIONS,
    weapons::READS,
    view::FUNCTIONS,
    voice::FUNCTIONS,
    weapons::FUNCTIONS,
    zones::FUNCTIONS,
];

/// What plugins can call: the name, what they need to be allowed for it, when, and what it does.
type Function = (
    &'static str,
    Permission,
    When,
    fn(&mut Call<'_, '_>) -> Answer,
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// While the server runs.
    Live,
    /// Also while the plugin is loaded: then it is done when the map starts, without an answer.
    Load,
}
use When::{Live, Load};

pub(super) use classes::{Classes, round_starts, tick as tick_classes};
pub(super) use data::joined as player_joined;
pub(super) use huds::other_text;
pub(super) use loads::item_class;
pub(super) use looking::{CallWatch, tick_watch};
pub(super) use looks::{
    box_dropped, deployed as weapon_deployed, model_to_wear, spawned as player_spawned,
};
pub(super) use menus::{chose as chose_in_menu, said as said_in_chat};
pub(super) use modes::{holds_round, infected, spares, stops_end};
pub(super) use open_menu::{leave_menu_of_game, note_menu};
pub(super) use pauses::{pause, unpause};
pub(super) use player_class::{knife_damage, may_have};
pub(super) use stats::count_shots;
pub(super) use zones::{after_move, before_move};

type Answer = Result<LiveValue, LiveError>;

fn function(name: &str) -> Option<&'static Function> {
    static ALL: OnceLock<HashMap<&str, &Function>> = OnceLock::new();
    let all = ALL.get_or_init(|| TOPICS.iter().copied().flatten().map(|f| (f.0, f)).collect());
    all.get(name).copied()
}

/// See [`crate::live::at_load`].
pub(crate) fn at_load(name: &str) -> Option<Permission> {
    function(name).filter(|f| f.2 == Load).map(|f| f.1)
}

/// The game, lent to the callback of `mod_id`.
pub(super) struct HostLive<'a, 'e> {
    core: &'a Arc<Mutex<ServerModHostCore>>,
    mod_id: &'a str,
    reach: RefCell<Reach<'a, 'e>>,
}

struct Reach<'a, 'e> {
    game: Option<&'a mut GameState>,
    eng: &'a mut EngineApi<'e>,
    touched: Touched,
}

impl<'a, 'e> HostLive<'a, 'e> {
    pub fn new(
        core: &'a Arc<Mutex<ServerModHostCore>>,
        mod_id: &'a str,
        game: Option<&'a mut GameState>,
        eng: &'a mut EngineApi<'e>,
    ) -> Self {
        let touched = Touched::default();
        Self {
            core,
            mod_id,
            reach: RefCell::new(Reach { game, eng, touched }),
        }
    }

    /// What the calls have changed.
    pub fn touched(self) -> Touched {
        self.reach.into_inner().touched
    }
}

impl LiveHost for HostLive<'_, '_> {
    fn call(
        &self,
        ops: Vec<EngineOp>,
        name: &str,
        args: &[LiveValue],
    ) -> (Result<LiveValue, LiveError>, Refresh) {
        let mut reach = self.reach.borrow_mut();
        let Reach { game, eng, touched } = &mut *reach;
        let mut new = apply_ops_core(self.core, game.as_deref_mut(), eng, self.mod_id, ops);
        let (function, memory, asking) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let permissions = core.mods.get(self.mod_id);
            let permissions = permissions.map(|m| m.package.manifest.permissions);
            let allowed = |p| permissions.is_some_and(|all| all.contains(p));
            let function = function(name).map(|f| {
                (
                    f,
                    clients::is_read(name)
                        || commands::is_read(name)
                        || weapons::is_read(name)
                        || round::is_read(name)
                        || clock::is_read(name)
                        || stats::is_read(name)
                        || server::is_read(name)
                        || hashes::is_read(name)
                        || plugins::is_read(name)
                        || items::is_read(name)
                        || things::is_read(name)
                        || allowed(f.1),
                )
            });
            (function, Arc::clone(&core.entities), core.messages.asking())
        };
        let mut work = 0;
        let result = match function {
            None => Err(LiveError::value(format!("there is no function `{name}`"))),
            Some((f, false)) => Err(LiveError::Permission(f.1)),
            Some((f, true)) => {
                let (result, done) = acting(
                    self.core,
                    game.as_deref_mut(),
                    eng,
                    self.mod_id,
                    |game, eng| {
                        let mut call = Call {
                            core: self.core,
                            mod_id: self.mod_id,
                            memory: &memory,
                            game,
                            eng,
                            args,
                            counted: "argument",
                            touched: Touched::default(),
                            work: Cell::new(0),
                            missed: Cell::new(false),
                        };
                        let result = match (f.3)(&mut call) {
                            _ if asking && call.missed.get() => Err(LiveError::Now(AWAY.into())),
                            result => result,
                        };
                        work = call.work.get();
                        (result, call.touched)
                    },
                );
                new.add(done);
                result
            }
        };
        if new.is_empty() {
            let refresh = Refresh {
                work,
                ..Refresh::default()
            };
            return (result, refresh);
        }
        touched.add(new.clone());
        let mut refresh = read_touched(self.core, game.as_deref(), eng, new);
        refresh.work = work;
        (result, refresh)
    }
}

/// One live call on its way: the game and the arguments, with the readers for them.
struct Call<'a, 'e> {
    core: &'a Arc<Mutex<ServerModHostCore>>,
    /// Who calls.
    mod_id: &'a str,
    memory: &'a SharedEntityMemory,
    game: Option<&'a mut GameState>,
    eng: &'a mut EngineApi<'e>,
    args: &'a [LiveValue],
    /// What `args` are, for the errors: the arguments, or the values of a row in one of them.
    counted: &'static str,
    touched: Touched,
    /// What it did with files, in KB: the plugin pays for it.
    work: Cell<u64>,
    /// It looked for the game, which was not there.
    missed: Cell<bool>,
}

const AWAY: &str = "the game is in the middle of something in this hook and cannot answer; ask \
                    before, or a moment later from a timer";

fn entity_value(id: Option<EdictId>) -> LiveValue {
    id.map_or(LiveValue::None, |id| {
        LiveValue::Entity(entity_handle(id.index, id.serial))
    })
}

impl<'e> Call<'_, 'e> {
    fn the_game_mut(&mut self) -> Option<(&mut GameState, &mut EngineApi<'e>)> {
        self.the_game();
        Some((self.game.as_deref_mut()?, self.eng))
    }
}

impl<'a> Call<'a, '_> {
    /// The game, for calls that are wrong without it.
    fn the_game(&self) -> Option<&GameState> {
        self.missed.set(self.missed.get() || self.game.is_none());
        self.game.as_deref()
    }

    /// Whether plugins are asked about something in the middle of a call of the game.
    fn asking(&self) -> bool {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.messages.asking()
    }

    /// An error in the hooks where the game cannot do anything, before a call has changed a thing.
    fn in_reach(&self) -> Result<(), LiveError> {
        match self.game.is_none() && self.asking() {
            true => Err(LiveError::Now(AWAY.into())),
            false => Ok(()),
        }
    }

    fn with_hooks<R>(
        &mut self,
        f: impl FnOnce(&mut EngineApi<'_>, &mut dyn AmxxCsHooks) -> R,
    ) -> R {
        self.the_game();
        self.with_hooks_or_none(f)
    }

    /// As `with_hooks`, for what the engine alone can answer as well.
    fn with_hooks_or_none<R>(
        &mut self,
        f: impl FnOnce(&mut EngineApi<'_>, &mut dyn AmxxCsHooks) -> R,
    ) -> R {
        match self.game.as_deref_mut() {
            Some(g) => f(self.eng, &mut GameStateAmxxHooks(g)),
            None => f(self.eng, &mut NoCsHooks),
        }
    }

    fn is_class(&self, id: EdictId, class: &str) -> bool {
        self.eng.ent(id).is_some_and(|v| v.classname == class)
    }

    fn arg(&self, at: usize) -> &LiveValue {
        self.args.get(at).unwrap_or(&LiveValue::None)
    }

    fn list(&self, at: usize) -> Result<&'a [LiveValue], LiveError> {
        match self.args.get(at) {
            Some(LiveValue::List(all)) => Ok(all),
            _ => Err(self.wrong(at, "a list")),
        }
    }

    fn wrong(&self, at: usize, wanted: &str) -> LiveError {
        LiveError::value(format!("{} {} must be {wanted}", self.counted, at + 1))
    }

    fn int(&self, at: usize) -> Result<i64, LiveError> {
        match self.arg(at) {
            LiveValue::Int(x) => Ok(*x),
            _ => Err(self.wrong(at, "a whole number")),
        }
    }

    fn float(&self, at: usize) -> Result<f32, LiveError> {
        match self.arg(at) {
            LiveValue::Int(x) => Ok(*x as f32),
            LiveValue::Float(x) if x.is_finite() => Ok(*x),
            _ => Err(self.wrong(at, "a number")),
        }
    }

    fn vec3(&self, at: usize) -> Result<Vec3, LiveError> {
        match self.arg(at) {
            LiveValue::Vec3(v) if Vec3::from_array(*v).is_finite() => Ok(Vec3::from_array(*v)),
            _ => Err(self.wrong(at, "three numbers")),
        }
    }

    fn text(&self, at: usize) -> Result<String, LiveError> {
        match self.arg(at) {
            LiveValue::Text(text) if text.contains('\0') || text.len() > 255 => {
                Err(self.wrong(at, "a text of at most 255 bytes"))
            }
            LiveValue::Text(text) => Ok(text.clone()),
            _ => Err(self.wrong(at, "a text")),
        }
    }

    /// The name of a model that the clients have, or no name.
    fn model(&self, at: usize) -> Result<String, LiveError> {
        let name = self.text(at)?;
        if name.is_empty() || self.eng.model_index(&name).is_some() {
            return Ok(name);
        }
        Err(LiveError::value(format!(
            "the players do not have the model `{name}`: `precache_model` it while the plugin is \
             loaded, and look into the log whether the server has the file"
        )))
    }

    /// The entity of a handle or index, if it is there.
    fn find(&self, at: usize) -> Result<Option<EdictId>, LiveError> {
        let number = match self.arg(at) {
            LiveValue::None => return Ok(None),
            LiveValue::Int(x) | LiveValue::Entity(x) => *x,
            _ => return Err(self.wrong(at, "an entity")),
        };
        let index = (number & 0xffff) as u16;
        let id = match u32::try_from((number >> 16) - 1) {
            Ok(serial) => Some(EdictId { index, serial }),
            Err(_) if (0..0x1_0000).contains(&number) => resolve_edict(self.eng, index),
            Err(_) => None,
        };
        Ok(id.filter(|id| self.eng.ent(*id).is_some()))
    }

    fn entity(&self, at: usize) -> Result<EdictId, LiveError> {
        self.find(at)?.ok_or_else(|| match self.arg(at) {
            LiveValue::Int(x) | LiveValue::Entity(x) => {
                LiveError::value(format!("the entity {} is not there any more", x & 0xffff))
            }
            _ => self.wrong(at, "an entity"),
        })
    }
}
