//! The parameters of the functions of `cs16`, and the one place where the arguments of a call find
//! them: by place or by name, never doubled, never unknown, never missing without a word.
//!
//! What a function does gets only [`Args`]: it cannot look at a place or a name that is not here.
//! The lists are those of `sdk/python/cs16.pyi`; a test compares them.

use std::collections::BTreeMap;

use crate::error::PyError;
use crate::value::{HeapObj, NativeObjKind, PyVal};
use crate::vm::PyVm;

/// The parameters of a function in their order:
///
/// - `"name"` has to be given, `"name?"` may be left out
/// - `"name|other"` is also taken as `other`, which older plugins write
/// - after `"*"` they are taken by name only, those before `"/"` by place only
/// - `"*args"` takes all other places, `"**fields"` all other names
/// - `"func@"` is the function of a decorator that may also be given at once: it takes the first
///   place only if a function is there
pub(crate) type Params = &'static [&'static str];

/// Functions with a name, and their parameters.
pub(crate) type Table = &'static [(&'static str, Params)];

/// What `mod.hook` and the other functions of `mod` take that are not in a topic of `live`.
pub(crate) const MOD: Table = &[
    (
        "info",
        &[
            "id?",
            "name?",
            "version?",
            "*",
            "author?",
            "description?",
            "permissions?",
            "fuel_per_frame?",
        ],
    ),
    (
        "hook",
        &["hook", "phase?", "priority?", "*", "post?", "only?"],
    ),
    (
        "chat_command",
        &[
            "*commands",
            "commands?",
            "suppress?|silent",
            "flags?",
            "description?",
        ],
    ),
    ("console_command", &["*commands", "flags?", "description?"]),
    ("timer", &["interval|delay", "repeat?", "arg?"]),
    ("export_fn", &["name", "callback?"]),
    ("on_event", &["event_name|name", "callback?"]),
    ("subscribe_event", &["event_name|name", "callback?"]),
    ("players", &["*", "alive_only?", "team?"]),
    ("all_players", &["*", "alive_only?", "team?"]),
    ("player", &["slot"]),
    ("entity", &["index"]),
    ("entities", &["classname?"]),
    ("precache_model", &["file"]),
    ("precache_generic", &["file"]),
    ("remove_entity", &["index"]),
    ("menu", MENU_NEW),
    ("chat_all", &["text"]),
    ("say_all", &["text"]),
    ("print_all", &["text"]),
    ("center_print", &["text", "slot?"]),
    (
        "hud",
        &[
            "text",
            "x?",
            "y?",
            "*",
            "slot?",
            "channel?",
            "rgba?|rgba1",
            "rgba2?",
            "effect?",
            "fadein?",
            "hold?",
            "fadeout?",
            "fxtime?",
        ],
    ),
    (
        "dhud",
        &[
            "text",
            "x?",
            "y?",
            "*",
            "slot?",
            "rgb?|color",
            "effect?",
            "fadein?",
            "hold?",
            "fadeout?",
            "fxtime?",
        ],
    ),
    (
        "screen_fade",
        &["duration?", "hold?", "flags?", "rgba?|color", "*", "slot?"],
    ),
    (
        "screen_shake",
        &["amplitude?", "duration?", "frequency?", "*", "slot?"],
    ),
    ("tr", &["key", "*args", "slot?", "**kwargs"]),
    ("load_lang_toml", &["src"]),
    ("load_lang_amxx", &["src"]),
    ("cvar", &["name", "default?"]),
    ("cvar_float", &["name", "default?"]),
    ("cvar_int", &["name", "default?"]),
    ("set_cvar", &["name", "value"]),
    (
        "set_timer",
        &["delay_sec|delay|interval", "callback", "repeat?", "arg?"],
    ),
    ("after", &["delay_sec|delay|interval", "callback", "arg?"]),
    ("repeat", &["delay_sec|delay|interval", "callback", "arg?"]),
    ("cancel_timer", &["timer_id"]),
    ("register_custom_weapon", &["spec"]),
    ("call_fn", &["name", "*args"]),
    ("emit_event", &["event_name|name", "payload?"]),
    ("http_post_json", &["url", "body", "callback?"]),
    ("precache_sound", &["sample"]),
    ("register_sound", &["sample"]),
    (
        "emit_sound",
        &[
            "ent_index",
            "sample",
            "channel?",
            "volume?",
            "attenuation?",
            "pitch?",
        ],
    ),
    ("change_level", &["map_name"]),
    ("server_exec", &["line"]),
    ("trace_fraction", &["start", "end"]),
    ("stand_spot", &["point", "max_drop?"]),
    ("walk_area", &["mins", "maxs", "max_distance", "spacing?"]),
    ("log", &["*args"]),
];

pub(crate) const VFX: Table = &[
    (
        "shockwave_ring",
        &[
            "origin",
            "radius?",
            "rgba?|color",
            "life?|life_decisec",
            "width?",
            "*",
            "slot?",
        ],
    ),
    (
        "laser_beam",
        &[
            "start",
            "end",
            "rgba?|color",
            "life?|life_decisec",
            "width?",
            "noise?",
            "*",
            "slot?",
        ],
    ),
    (
        "follow_trail",
        &[
            "ent_index",
            "rgba?|color",
            "life?|life_decisec",
            "width?",
            "*",
            "slot?",
        ],
    ),
    ("kill_beam", &["ent_index", "*", "slot?"]),
    (
        "aura_light",
        &[
            "origin",
            "radius?",
            "rgb?|color",
            "life?|life_decisec",
            "decay?",
            "*",
            "slot?",
        ],
    ),
    ("sparks", &["origin", "*", "slot?"]),
    (
        "implosion",
        &[
            "origin",
            "radius?",
            "count?",
            "life?|life_decisec",
            "*",
            "slot?",
        ],
    ),
    ("teleport_splash", &["origin", "*", "slot?"]),
    ("lava_splash", &["origin", "*", "slot?"]),
    ("explosion", &["origin", "scale?", "flags?", "*", "slot?"]),
    (
        "blood_stream",
        &["origin", "direction|dir", "color?", "speed?", "*", "slot?"],
    ),
    ("world_decal", &["origin", "decal_name|name", "*", "slot?"]),
];

pub(crate) const STORAGE: Table = &[
    ("get", &["key", "default?"]),
    ("set", &["key", "value"]),
    ("delete", &["key"]),
    ("remove", &["key"]),
    ("pop", &["key"]),
    ("keys", &[]),
    ("items", &[]),
];

pub(crate) const LEADERBOARD: Table = &[
    ("upsert", &["table", "key", "score", "payload?"]),
    ("rank", &["table", "key"]),
    ("top", &["table", "offset?", "limit?"]),
    ("count", &["table"]),
    ("remove", &["table", "key"]),
];

pub(crate) const MENU: Table = &[
    ("add_item", &["label", "info?", "enabled?"]),
    ("add_blank", &[]),
    ("add_text", &["label"]),
    ("set_labels", &["*", "back?", "next?", "exit?"]),
    ("show", &["player|slot", "page?", "time?"]),
    ("display", &["player|slot", "page?", "time?"]),
    ("destroy", &[]),
];

pub(crate) const PLAYER: Table = &[
    ("tr", &["key", "*args", "**kwargs"]),
    ("has_flag", &["flag"]),
    ("has_weapon", &["weapon_id"]),
    ("weapon_clip", &["weapon_id?"]),
    ("bpammo_of", &["weapon_id?"]),
    ("get_bpammo", &["weapon_id?"]),
    ("set_health", &["hp"]),
    ("set_max_health", &["hp"]),
    ("set_armor", &["amount|armor", "kind?"]),
    ("set_money", &["amount", "flash?"]),
    ("add_money", &["delta", "flash?"]),
    ("reset_score", &[]),
    ("set_score", &["frags", "deaths"]),
    ("set_team", &["team", "model_class?"]),
    ("give_item", &["item_name"]),
    ("give_custom_weapon", &["id_name"]),
    ("strip_weapons", &["keep_knife?"]),
    ("set_weapon_clip", &["weapon_id", "clip"]),
    ("set_bpammo", &["weapon_id", "amount"]),
    ("set_defuser", &["has?"]),
    ("set_nvg", &["has?"]),
    ("drop_slot", &["inv_slot"]),
    ("slap", &["damage?|power", "random_dir?|random_vel"]),
    ("slay", &["preserve_frags?"]),
    ("respawn", &[]),
    ("damage", &["amount|damage", "attacker?", "bits?"]),
    ("set_godmode", &["enabled?"]),
    ("set_noclip", &["enabled?"]),
    ("set_maxspeed", &["speed"]),
    ("set_gravity", &["gravity"]),
    ("set_footsteps", &["silent?"]),
    ("set_rendering", &["fx?", "rgb?|color", "mode?", "amount?"]),
    ("set_model", &["model"]),
    ("reset_model", &[]),
    ("set_angles", &["angles"]),
    ("set_origin", &["origin"]),
    ("set_velocity", &["velocity"]),
    ("chat", &["text"]),
    ("say", &["text"]),
    ("print", &["text"]),
    ("console", &["text"]),
    ("center_print", &["text"]),
    (
        "hud",
        &[
            "text",
            "x?",
            "y?",
            "*",
            "channel?",
            "rgba?|rgba1",
            "rgba2?",
            "effect?",
            "fadein?",
            "hold?",
            "fadeout?",
            "fxtime?",
        ],
    ),
    (
        "dhud",
        &[
            "text",
            "x?",
            "y?",
            "*",
            "rgb?|color",
            "effect?",
            "fadein?",
            "hold?",
            "fadeout?",
            "fxtime?",
        ],
    ),
    ("show_motd", &["title", "body|html"]),
    (
        "screen_fade",
        &["duration?", "hold?", "flags?", "rgba?|color"],
    ),
    ("screen_shake", &["amplitude?", "duration?", "frequency?"]),
    (
        "plain_hud",
        &["text", "x?", "y?", "*", "rgb?|color", "channel?"],
    ),
    ("bar_time", &["seconds"]),
    ("show_menu", &["menu", "page?", "time?"]),
    (
        "emit_sound",
        &["sample", "channel?", "volume?", "attenuation?", "pitch?"],
    ),
    ("kick", &["reason?"]),
    ("set_lang", &["code"]),
];

pub(crate) const ENTITY: Table = &[("remove", &[])];

pub(crate) const PLAYER_NEW: Params = &["slot"];

pub(crate) const MENU_NEW: Params = &[
    "title",
    "callback?",
    "*",
    "per_page?",
    "allow_exit?",
    "back_label?",
    "next_label?",
    "exit_label?",
    "number_color?",
    "items?",
];

pub(crate) const CUSTOM_WEAPON_NEW: Params = &[
    "id_name|id",
    "base_weapon?|base",
    "display_name?|name",
    "*",
    "v_model?",
    "p_model?",
    "w_model?",
    "fire_sound?|sound",
    "damage_mult?",
    "clip_size?",
    "deploy_speed_mult?",
    "recoil_mult?",
    "knockback?",
    "cost?",
    "damage?",
    "fire_rate?",
    "clip?",
    "reserve?",
    "reload_time?",
    "recoil?",
    "spread?|spread_mult",
    "speed?",
    "price?",
    "reload_sound?",
    "deploy_sound?",
];

pub(crate) fn params_in(table: Table, name: &str) -> Option<Params> {
    table.iter().find(|f| f.0 == name).map(|f| f.1)
}

/// One parameter of [`Params`] that has a name.
#[derive(Clone, Copy)]
struct Param {
    name: &'static str,
    others: &'static str,
    optional: bool,
    by_place: bool,
    by_name: bool,
    /// See `"func@"`.
    decorated: bool,
}

impl Param {
    fn is(&self, name: &str) -> bool {
        self.by_name && (self.name == name || self.others.split('|').any(|other| other == name))
    }
}

/// The name of a parameter without its signs.
pub(crate) fn plain(param: &'static str) -> &'static str {
    let end = param.find(['?', '|', '@']).unwrap_or(param.len());
    &param[..end]
}

/// The parameters with names, and whether there is a `*args` and a `**kwargs`.
fn read(params: Params) -> (Vec<Param>, bool, bool) {
    let only_by_place = params.iter().position(|p| *p == "/").unwrap_or(0);
    let (mut places, mut any_place, mut any_name) = (true, false, false);
    let mut out = Vec::with_capacity(params.len());
    for (at, param) in params.iter().enumerate() {
        match *param {
            "/" => {}
            "*" => places = false,
            p if p.starts_with("**") => any_name = true,
            p if p.starts_with('*') => (places, any_place) = (false, true),
            p => out.push(Param {
                name: plain(p),
                others: p.split_once('|').map_or("", |(_, others)| others),
                optional: p.contains(['?', '@']),
                by_place: places,
                by_name: at >= only_by_place,
                decorated: p.contains('@'),
            }),
        }
    }
    (out, any_place, any_name)
}

/// The arguments of one call, each at its parameter.
#[derive(Debug)]
pub(crate) struct Args<'a> {
    function: &'a str,
    values: Vec<(&'static str, Option<PyVal>)>,
    /// `*args`
    pub rest: Vec<PyVal>,
    /// `**kwargs`
    pub named: BTreeMap<String, PyVal>,
}

/// Gives every argument to its parameter, or says what is wrong with the call.
pub(crate) fn bind<'a>(
    vm: &PyVm,
    function: &'a str,
    params: Params,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
) -> Result<Args<'a>, PyError> {
    let wrong = |why: String| Err(vm.runtime_err("TypeError", format!("{function}() {why}")));
    let (params, any_place, any_name) = read(params);
    let mut values: Vec<_> = params.iter().map(|p| (p.name, None)).collect();
    let places = params.iter().filter(|p| p.by_place).count();
    let skipped = match (params.first(), args.first()) {
        (Some(first), Some(arg)) if first.decorated => usize::from(!is_function(vm, arg)),
        _ => 0,
    };
    let given = args.len();
    if given + skipped > places && !any_place {
        let most = places - skipped;
        let by_name = params.iter().any(|p| !p.by_place);
        let hint = match by_name {
            true => "; the others are given by their names",
            false => "",
        };
        return wrong(format!(
            "takes at most {most} argument{}, not {given}{hint}",
            if most == 1 { "" } else { "s" }
        ));
    }
    let mut args = args.into_iter();
    for value in values.iter_mut().skip(skipped).take(places - skipped) {
        let Some(arg) = args.next() else { break };
        value.1 = Some(arg);
    }
    let rest = args.collect();
    let mut named = BTreeMap::new();
    for (name, arg) in kwargs {
        match params.iter().position(|p| p.is(&name)) {
            Some(at) if values[at].1.is_some() => {
                let name = params[at].name;
                return wrong(format!("got multiple values for argument '{name}'"));
            }
            Some(at) => values[at].1 = Some(arg),
            None if any_name => {
                named.insert(name, arg);
            }
            None => {
                let names = params.iter().filter(|p| p.by_name).map(|p| p.name);
                let names: Vec<_> = names.collect();
                let has = match names.is_empty() {
                    true => "it takes none".to_string(),
                    false => format!("it takes {}", names.join(", ")),
                };
                return wrong(format!(
                    "got an unexpected keyword argument '{name}'; {has}"
                ));
            }
        }
    }
    let missing = params
        .iter()
        .zip(&values)
        .find(|(p, v)| !p.optional && v.1.is_none());
    if let Some((param, _)) = missing {
        let hint = match param.name {
            "func" => "; as a decorator it is written without brackets",
            _ => "",
        };
        return wrong(format!("missing required argument '{}'{hint}", param.name));
    }
    Ok(Args {
        function,
        values,
        rest,
        named,
    })
}

/// [`bind`] for a function of a table.
pub(crate) fn bind_in<'a>(
    vm: &PyVm,
    table: Table,
    function: &'a str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
) -> Result<Args<'a>, PyError> {
    let Some(params) = params_in(table, function) else {
        let why = format!("there is no function '{function}'");
        return Err(vm.runtime_err("AttributeError", why));
    };
    bind(vm, function, params, args, kwargs)
}

/// Whether a value can be called back later.
pub(crate) fn is_function(vm: &PyVm, value: &PyVal) -> bool {
    vm.callable(value)
}

impl Args<'_> {
    /// All parameters in their order, `None` for those that were left out.
    pub fn list<const N: usize>(self) -> [PyVal; N] {
        debug_assert_eq!(self.values.len(), N, "{}()", self.function);
        let mut values = self.values.into_iter();
        let mut next = || values.next().and_then(|(_, value)| value);
        std::array::from_fn(|_| next().unwrap_or(PyVal::None))
    }

    /// Every parameter in its order with what was given for it.
    pub fn into_values(self) -> impl Iterator<Item = (&'static str, Option<PyVal>)> {
        self.values.into_iter()
    }

    /// What was given for a parameter, also `None`.
    pub fn given(&self, name: &str) -> Option<&PyVal> {
        let found = self.values.iter().find(|(n, _)| *n == name);
        debug_assert!(found.is_some(), "{}() has no '{name}'", self.function);
        found?.1.as_ref()
    }

    /// What was given for a parameter; a `None` stands for its usual value.
    pub fn get(&self, name: &str) -> Option<&PyVal> {
        self.given(name).filter(|v| !matches!(v, PyVal::None))
    }

    /// How a message names a parameter.
    fn what(&self, name: &str) -> String {
        format!("{}(): {name}", self.function)
    }

    /// For a parameter that has to be there: `None` is as wrong as any other wrong type.
    fn needed(&self, name: &str) -> &PyVal {
        self.given(name).unwrap_or(&PyVal::None)
    }

    pub fn float(&self, vm: &PyVm, name: &str) -> Result<f64, PyError> {
        number(vm, &self.what(name), self.needed(name))
    }

    pub fn float_or(&self, vm: &PyVm, name: &str, usual: f64) -> Result<f64, PyError> {
        let given = self.get(name);
        given.map_or(Ok(usual), |v| number(vm, &self.what(name), v))
    }

    pub fn int(&self, vm: &PyVm, name: &str) -> Result<i64, PyError> {
        whole(vm, &self.what(name), self.needed(name))
    }

    pub fn int_or(&self, vm: &PyVm, name: &str, usual: i64) -> Result<i64, PyError> {
        let given = self.get(name);
        given.map_or(Ok(usual), |v| whole(vm, &self.what(name), v))
    }

    /// A number that goes into one byte; what is outside becomes `least` or 255.
    pub fn byte_or(&self, vm: &PyVm, name: &str, usual: u8, least: u8) -> Result<u8, PyError> {
        let value = self.int_or(vm, name, usual.into())?;
        Ok(value.clamp(least.into(), 255) as u8)
    }

    /// A text; everything but `None` has one.
    pub fn text(&self, vm: &PyVm, name: &str) -> Result<String, PyError> {
        match self.get(name) {
            Some(value) => Ok(vm.val_to_str(value)),
            None => Err(not(vm, &self.what(name), "a text", &PyVal::None)),
        }
    }

    pub fn text_or(&self, vm: &PyVm, name: &str, usual: &str) -> String {
        let given = self.get(name);
        given.map_or_else(|| usual.to_string(), |v| vm.val_to_str(v))
    }

    pub fn flag(&self, vm: &PyVm, name: &str, usual: bool) -> bool {
        self.get(name).map_or(usual, |v| vm.is_truthy(v))
    }

    /// The slot of a `Player` or a number from 0 to 31.
    pub fn slot(&self, vm: &PyVm, name: &str) -> Result<u8, PyError> {
        slot(vm, &self.what(name), self.needed(name))
    }

    /// As [`Self::slot`]; `None` is everybody or nobody.
    pub fn slot_or_none(&self, vm: &PyVm, name: &str) -> Result<Option<u8>, PyError> {
        let given = self.get(name);
        given.map(|v| slot(vm, &self.what(name), v)).transpose()
    }

    /// The number of an `Entity`, of a `Player`, or the number itself.
    pub fn entity(&self, vm: &PyVm, name: &str) -> Result<u16, PyError> {
        entity(vm, &self.what(name), self.needed(name))
    }

    pub fn place(&self, vm: &PyVm, name: &str) -> Result<[f32; 3], PyError> {
        place(vm, &self.what(name), self.needed(name))
    }

    pub fn rgb_or(&self, vm: &PyVm, name: &str, usual: [u8; 3]) -> Result<[u8; 3], PyError> {
        let given = self.get(name);
        let color = given.map(|v| color::<3>(vm, &self.what(name), v));
        color.unwrap_or(Ok(usual))
    }

    pub fn rgba_or(&self, vm: &PyVm, name: &str, usual: [u8; 4]) -> Result<[u8; 4], PyError> {
        let given = self.get(name);
        let color = given.map(|v| color::<4>(vm, &self.what(name), v));
        color.unwrap_or(Ok(usual))
    }

    /// A function that is called back later, if one was given.
    pub fn function(&self, vm: &PyVm, name: &str) -> Result<Option<PyVal>, PyError> {
        match self.get(name) {
            None => Ok(None),
            Some(f) if is_function(vm, f) => Ok(Some(f.clone())),
            Some(other) => Err(not(vm, &self.what(name), "a function", other)),
        }
    }
}

/// `what` has a value of a type that cannot be there.
pub(crate) fn not(vm: &PyVm, what: &str, wanted: &str, value: &PyVal) -> PyError {
    let is = match value {
        PyVal::None => "None".to_string(),
        value => vm.type_name(value),
    };
    vm.runtime_err("TypeError", format!("{what} must be {wanted}, not {is}"))
}

pub(crate) fn number(vm: &PyVm, what: &str, value: &PyVal) -> Result<f64, PyError> {
    let x = value
        .as_float()
        .ok_or_else(|| not(vm, what, "a number", value))?;
    match x.is_finite() {
        true => Ok(x),
        false => Err(vm.runtime_err("ValueError", format!("{what} must be a finite number"))),
    }
}

/// A whole number; what a fraction has behind the point is cut off.
pub(crate) fn whole(vm: &PyVm, what: &str, value: &PyVal) -> Result<i64, PyError> {
    match value.as_int() {
        Some(x) => Ok(x),
        None => number(vm, what, value).map(|x| x as i64),
    }
}

/// A number for the 32 bits a field of the game has; more than fits becomes the largest one.
pub(crate) fn whole32(vm: &PyVm, what: &str, value: &PyVal) -> Result<i32, PyError> {
    Ok(clamp32(whole(vm, what, value)?))
}

pub(crate) fn clamp32(x: i64) -> i32 {
    x.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

pub(crate) fn slot(vm: &PyVm, what: &str, value: &PyVal) -> Result<u8, PyError> {
    let wanted = "a Player or a slot";
    let number = match value {
        PyVal::Handle(id) => match vm.heap.get(*id) {
            Some(HeapObj::Native(NativeObjKind::Player(slot))) => i64::from(*slot),
            Some(HeapObj::Native(NativeObjKind::Entity(e))) => (*e & 0xffff) - 1,
            _ => return Err(not(vm, what, wanted, value)),
        },
        PyVal::Int(x) => *x,
        _ => return Err(not(vm, what, wanted, value)),
    };
    let slot = u8::try_from(number).ok().filter(|s| *s < 32);
    slot.ok_or_else(|| {
        let why = format!("{what} must be a Player or a slot from 0 to 31, not {number}");
        vm.runtime_err("ValueError", why)
    })
}

pub(crate) fn entity(vm: &PyVm, what: &str, value: &PyVal) -> Result<u16, PyError> {
    let wanted = "an Entity, a Player or the number of an entity";
    let number = match value {
        PyVal::Handle(id) => match vm.heap.get(*id) {
            Some(HeapObj::Native(NativeObjKind::Player(slot))) => i64::from(*slot) + 1,
            Some(HeapObj::Native(NativeObjKind::Entity(e))) => *e & 0xffff,
            _ => return Err(not(vm, what, wanted, value)),
        },
        PyVal::Int(x) => *x,
        _ => return Err(not(vm, what, wanted, value)),
    };
    u16::try_from(number).map_err(|_| {
        let why = format!("{what}: there is no entity {number}");
        vm.runtime_err("ValueError", why)
    })
}

/// Three finite numbers.
pub(crate) fn place(vm: &PyVm, what: &str, value: &PyVal) -> Result<[f32; 3], PyError> {
    let wrong = || not(vm, what, "three numbers (x, y, z)", value);
    let all = vm.all_of(value).map_err(|_| wrong())?;
    let mut out = [0.0; 3];
    if all.len() != out.len() {
        let why = format!(
            "{what} must have three numbers (x, y, z), not {}",
            all.len()
        );
        return Err(vm.runtime_err("ValueError", why));
    }
    for (to, x) in out.iter_mut().zip(&all) {
        *to = x.as_float().ok_or_else(wrong)? as f32;
        if !to.is_finite() {
            let why = format!("{what} must have finite numbers");
            return Err(vm.runtime_err("ValueError", why));
        }
    }
    Ok(out)
}

/// `(r, g, b)` or `(r, g, b, a)` with numbers from 0 to 255, or all of them in one number.
/// Without the last one it is 255; where there is none, it is not looked at.
pub(crate) fn color<const N: usize>(
    vm: &PyVm,
    what: &str,
    value: &PyVal,
) -> Result<[u8; N], PyError> {
    if let PyVal::Int(packed) = value {
        let bytes = (*packed as u32).to_be_bytes();
        return Ok(std::array::from_fn(|i| bytes[4 - N + i]));
    }
    let wanted = match N {
        3 => "a color (r, g, b)",
        _ => "a color (r, g, b) or (r, g, b, a)",
    };
    let wrong = || not(vm, what, wanted, value);
    let all = vm.all_of(value).map_err(|_| wrong())?;
    if !(3..=4).contains(&all.len()) {
        let why = format!("{what} must be {wanted}, not {} numbers", all.len());
        return Err(vm.runtime_err("ValueError", why));
    }
    let mut out = [255; N];
    for (to, x) in out.iter_mut().zip(&all) {
        let x = x.as_float().ok_or_else(wrong)?;
        *to = x.clamp(0.0, 255.0) as u8;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
