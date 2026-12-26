//! Messages to the clients: sent value by value, heard, changed and held back.
//!
//! A message goes out in the middle of something the game does, so the game itself is not at hand
//! while plugins are asked about it. What they ask for then waits in [`Messages::waiting`] until the
//! game has returned, as does what they are told after a message was sent.

use cs_proto48::messages::svc;
use cs_proto48::msgcheck::{self, Known};

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("message_send", Permission::RawMessages, Live, |c| {
        c.message_send()
    }),
    ("message_only", Permission::Messages, Load, |c| {
        c.message_only()
    }),
    ("class_only", Permission::Entities, Load, |c| c.class_only()),
    ("message_args", Permission::Messages, Live, |c| {
        c.message_args()
    }),
    ("message_set", Permission::RawMessages, Live, |c| {
        c.message_set()
    }),
];

/// The hooks whose event has the class of an entity first.
const CLASS_HOOKS: [HookId; 8] = [
    HookId::AddToFullPack,
    HookId::EntitySound,
    HookId::EntityUse,
    HookId::MapKeyValues,
    HookId::SetModel,
    HookId::SpawnEntity,
    HookId::Think,
    HookId::Touch,
];

/// `message_only` and `class_only` while the plugin is loaded count from then on: the first things
/// of a map happen before the calls of that time are done.
pub(in crate::server_host) fn note_wanted(hooks: &mut HookTable, mod_id: &str, op: &EngineOp) {
    let EngineOp::Live { name, args } = op else {
        return;
    };
    let (hook, name) = match (name.as_str(), args.as_slice()) {
        ("message_only", [name, ..]) => (Some(HookId::UserMessage), name),
        ("class_only", [LiveValue::Text(hook), class, ..]) => (HookId::from_name(hook), class),
        _ => return,
    };
    let name = match name {
        LiveValue::Text(name) => Some(name.as_str()),
        _ => None,
    };
    if let Some(hook) = hook {
        hooks.want(mod_id, hook, name);
    }
}

/// The most messages that wait to be told of; a frame has far less.
const MAX_SENT: usize = 256;
/// The longest text of any message (`TE_TEXTMESSAGE`).
const MAX_TEXT: usize = 511;

/// The messages of the engine itself that the game sends, with our names for them.
const ENGINE: [(&str, u8); 4] = [
    ("temp_entity", svc::TEMP_ENTITY),
    ("weapon_anim", svc::WEAPONANIM),
    ("room_type", svc::ROOMTYPE),
    ("intermission", svc::INTERMISSION),
];

fn engine_number(name: &str) -> Option<u8> {
    ENGINE.iter().find(|m| m.0 == name).map(|m| m.1)
}

/// What is known about messages between two calls.
#[derive(Default)]
pub(in crate::server_host) struct Messages {
    /// What plugins are asked about right now. A message can cause another one.
    current: Vec<Current>,
    /// Sent, and to be told of when the game is at hand.
    sent: Vec<(ActiveEvent, Vec<AmxxMsgArg>)>,
    /// What plugins asked for while the game was not at hand.
    waiting: Vec<Waiting>,
    /// The plugins whose answers led to what happens now. They are not asked about it: a hook that
    /// plays a sound would hear that one, too, and never end.
    causes: Vec<String>,
    /// Whether something is carried out that plugins asked for in such an answer.
    echo: Echo,
    /// How many calls of plugins that has led to in this frame.
    echoes: usize,
    /// The plugin that runs, and the ones whose functions it has called, one inside the other.
    callers: Vec<String>,
    /// What plugins of AMX Mod X are asked about.
    amxx: AmxxPart,
    /// How many messages plugins are asked about.
    asking: u32,
    /// What plugins send when they are told of a message is not told of again, or two plugins that
    /// answer each other would never end.
    quiet: bool,
}

struct Waiting {
    mod_id: String,
    ops: Vec<EngineOp>,
    from: Chain,
}

#[derive(Default, Clone, Copy, PartialEq, PartialOrd)]
enum Echo {
    #[default]
    No,
    Yes,
    /// It was asked for in a frame that had too much of it: nobody is asked about it.
    Unheard,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum AmxxPart {
    #[default]
    Nothing,
    /// A call of the engine or a message that is about to go out.
    Forward,
    /// `register_event`: a message that went out.
    Event,
}

/// What came of a function that another plugin has called.
pub(in crate::server_host) struct SideEffect {
    pub mod_id: String,
    pub outcome: ModCallOutcome,
    pub from: Chain,
}

/// What led to something that a plugin asks for.
#[derive(Default, Clone)]
pub(in crate::server_host) struct Chain {
    causes: Vec<String>,
    echo: Echo,
}

/// Stands for all plugins of AMX Mod X.
pub(in crate::server_host) const AMXX: &str = "AMX Mod X";

/// The most calls of plugins in one frame that follow from answers of plugins, whoever the causes
/// are. A round that starts with 32 players, for each of whom an answer sends menus and texts that
/// ten plugins hear, stays below it.
const MAX_ECHOES: usize = 4096;

struct Current {
    name: String,
    args: Vec<AmxxMsgArg>,
    changed: bool,
    sent: bool,
}

impl Messages {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.waiting.retain(|w| w.mod_id != mod_id);
    }

    /// Whether the game is out of reach because plugins are asked about a message.
    pub fn asking(&self) -> bool {
        self.asking > 0
    }

    pub fn wait(&mut self, mod_id: &str, ops: Vec<EngineOp>) {
        let from = Chain {
            causes: with(&self.causes, [mod_id]),
            echo: self.next_echo(),
        };
        let mod_id = mod_id.to_string();
        self.waiting.push(Waiting { mod_id, ops, from });
    }

    /// A plugin is called. What it gives back is for [`leave`](Self::leave).
    pub fn enter(&mut self, mod_id: &str) -> Vec<String> {
        std::mem::replace(&mut self.callers, vec![mod_id.to_string()])
    }

    pub fn leave(&mut self, outer: Vec<String>) {
        self.callers = outer;
    }

    /// The plugin that runs calls a function of this one, until [`called`](Self::called).
    pub fn calls(&mut self, mod_id: &str) {
        self.callers.push(mod_id.to_string());
    }

    /// Where the wishes of the function come from that has just ended.
    pub fn called(&mut self) -> Chain {
        let asked = self.asking() || self.amxx == AmxxPart::Forward;
        let causes = match asked {
            true => with(&self.causes, self.callers.iter().map(String::as_str)),
            false => self.causes.clone(),
        };
        self.callers.pop();
        let echo = match asked || self.amxx == AmxxPart::Event {
            true => self.next_echo(),
            false => self.echo,
        };
        Chain { causes, echo }
    }

    fn next_echo(&self) -> Echo {
        match self.echoes > MAX_ECHOES {
            true => Echo::Unheard,
            false => Echo::Yes,
        }
    }

    pub fn new_frame(&mut self) {
        self.echoes = 0;
    }
}

fn with<'a>(causes: &[String], mods: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut all = causes.to_vec();
    for id in mods {
        if !all.iter().any(|cause| cause == id) {
            all.push(id.to_string());
        }
    }
    all
}

/// Whether so many more plugins may be called about what follows from answers of plugins.
fn may_echo(core: &mut ServerModHostCore, calls: usize, what: &str) -> bool {
    let messages = &mut core.messages;
    match messages.echo {
        Echo::No => return true,
        Echo::Yes => {}
        Echo::Unheard => return false,
    }
    let before = messages.echoes;
    messages.echoes += calls;
    if messages.echoes <= MAX_ECHOES {
        return true;
    }
    if before <= MAX_ECHOES {
        // What waits already would go on with it in the next frame.
        let waiting = messages.waiting.iter_mut();
        waiting.for_each(|w| w.from.echo = Echo::Unheard);
        let mut mods = messages.causes.clone();
        mods.sort();
        let mods = match mods.is_empty() {
            true => AMXX.to_string(),
            false => mods.join(", "),
        };
        if core.told.insert((mods.clone(), "echo")) {
            warn!(
                "[{mods}] what they do when they hear of `{what}` makes plugins hear of it again, \
                 more than {MAX_ECHOES} times in one frame; the rest is not reported to plugins"
            );
        }
    }
    false
}

/// Whom to ask about something, without those who are the cause of it.
fn start_asking(core: &mut ServerModHostCore, hook: HookId, mut mods: Vec<String>) -> Vec<String> {
    let messages = &mut core.messages;
    messages.asking += 1;
    mods.retain(|id| !messages.causes.contains(id));
    if !may_echo(core, mods.len(), hook.as_name()) {
        mods.clear();
    }
    mods
}

/// Before plugins of AMX Mod X are asked about something, unless they are the cause of it. `None`:
/// they are not to be asked. The value is for [`end_forward`].
pub(in crate::server_host) fn start_forward(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    what: &str,
) -> Option<Vec<String>> {
    // Taken when the host itself does it in the middle of its own work.
    let Ok(mut core) = core_arc.try_lock() else {
        return Some(Vec::new());
    };
    if core.messages.causes.iter().any(|cause| cause == AMXX) || !may_echo(&mut core, 1, what) {
        return None;
    }
    core.messages.amxx = AmxxPart::Forward;
    Some(core.messages.enter(AMXX))
}

pub(in crate::server_host) fn end_forward(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    outer: Vec<String>,
) {
    if let Ok(mut core) = core_arc.try_lock() {
        core.messages.amxx = AmxxPart::Nothing;
        core.messages.leave(outer);
    }
}

/// Whether plugins of AMX Mod X are told of a message that went out.
pub(in crate::server_host) fn tells_event(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    name: &str,
) -> bool {
    let core = core_arc.try_lock();
    core.map_or(true, |mut core| may_echo(&mut core, 1, name))
}

/// Runs `tell`, which tells plugins of AMX Mod X of messages that went out.
pub(in crate::server_host) fn telling_events(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    tell: impl FnOnce(),
) {
    let set = |part| {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut core.messages.amxx, part)
    };
    let outer = set(AmxxPart::Event);
    tell();
    set(outer);
}

/// Does what plugins asked for in functions that others have called.
pub(in crate::server_host) fn apply_side_ops(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    all: Vec<(String, Vec<EngineOp>, Chain)>,
) -> Touched {
    let mut touched = Touched::default();
    for (mod_id, ops, from) in all {
        let outer = {
            let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
            let messages = &mut core.messages;
            let causes = with(&messages.causes, from.causes.iter().map(String::as_str));
            let echo = match messages.echo < from.echo {
                true => from.echo,
                false => messages.echo,
            };
            (
                std::mem::replace(&mut messages.causes, causes),
                std::mem::replace(&mut messages.echo, echo),
            )
        };
        touched.add(apply_ops_core(
            core_arc,
            game.as_deref_mut(),
            eng,
            &mod_id,
            ops,
        ));
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        (core.messages.causes, core.messages.echo) = outer;
    }
    touched
}

/// The plugins that want to hear of the message.
fn listeners(core: &ServerModHostCore, phase: HookPhase, name: &str) -> Vec<String> {
    let names = [name.to_string()];
    let mut mods = core.hooks.listeners(HookId::UserMessage, phase, &names);
    mods.retain(|id| {
        let manifest = core.mods.get(id).map(|m| &m.package.manifest);
        manifest.is_some_and(|m| m.permissions.contains(Permission::Messages))
    });
    mods
}

fn to_live(args: &[AmxxMsgArg]) -> LiveValue {
    let value = |arg: &AmxxMsgArg| match arg {
        AmxxMsgArg::Angle(x) | AmxxMsgArg::Coord(x) => LiveValue::Float(*x),
        AmxxMsgArg::Str(text) => LiveValue::Text(text.clone()),
        number => number.as_int().into(),
    };
    LiveValue::List(args.iter().map(value).collect())
}

fn event(dest: MsgDest, name: &str, args: &[AmxxMsgArg]) -> ActiveEvent {
    let (slot, origin) = match dest {
        MsgDest::One(slot) | MsgDest::OneUnreliable(slot) => (i32::from(slot), None),
        MsgDest::Pvs(origin) | MsgDest::Pas(origin) => (-1, Some(origin)),
        MsgDest::All | MsgDest::Broadcast | MsgDest::Init => (-1, None),
    };
    let [x, y, z] = origin.unwrap_or_default().to_array();
    let mut payload = Vec::new();
    to_live(args).encode(&mut payload);
    ActiveEvent {
        i32_args: [slot, origin.is_some().into(), 0, 0, 0, 0],
        f32_args: [x, y, z, 0.0],
        str_args: [name.to_string(), String::new(), String::new()],
        payload,
        ..Default::default()
    }
}

/// What becomes of a message.
pub(in crate::server_host) enum Told {
    Pass,
    /// A plugin changed the values.
    Changed,
    Block,
}

/// The name plugins know a message by; `name` has the engine's own in digits.
fn known_name(name: &str) -> &str {
    let number = name.parse::<u8>().ok();
    let known = number.and_then(|n| ENGINE.iter().find(|m| m.1 == n));
    known.map_or(name, |m| m.0)
}

/// Asks the plugins about a message that is about to go out.
pub(in crate::server_host) fn ask(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &mut EngineApi<'_>,
    dest: MsgDest,
    name: &str,
    args: &mut Vec<AmxxMsgArg>,
) -> Told {
    let name = known_name(name);
    let mods = {
        // Taken when the host itself sends something in the middle of its own work.
        let Ok(mut core) = core_arc.try_lock() else {
            return Told::Pass;
        };
        let mods = listeners(&core, HookPhase::Pre, name);
        if mods.is_empty() {
            return Told::Pass;
        }
        core.messages.current.push(Current {
            name: name.to_string(),
            args: args.clone(),
            changed: false,
            sent: false,
        });
        start_asking(&mut core, HookId::UserMessage, mods)
    };
    let ev = event(dest, name, args);
    let hook = (HookId::UserMessage, HookPhase::Pre);
    let result = dispatch_to(core_arc, None, eng, hook, &ev, mods);
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    core.messages.asking -= 1;
    let current = core.messages.current.pop();
    if result.action == HookAction::Supercede {
        return Told::Block;
    }
    match current {
        Some(current) if current.changed => {
            *args = current.args;
            Told::Changed
        }
        _ => Told::Pass,
    }
}

/// Asks plugins about something else that the engine does in the middle of a call of the game.
pub(in crate::server_host) fn ask_plugins(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &mut EngineApi<'_>,
    (hook, phase): (HookId, HookPhase),
    ev: &ActiveEvent,
) -> HookAction {
    // Taken when the host itself does it in the middle of its own work.
    let Ok(mut core) = core_arc.try_lock() else {
        return HookAction::Continue;
    };
    let mods = core.hooks.listeners(hook, phase, &ev.str_args);
    let mods = start_asking(&mut core, hook, mods);
    drop(core);
    let result = dispatch_to(core_arc, None, eng, (hook, phase), ev, mods);
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    core.messages.asking -= 1;
    result.action
}

/// Keeps a message that went out for the plugins that want to know it afterwards.
pub(in crate::server_host) fn note_sent(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    dest: MsgDest,
    name: &str,
    args: impl FnOnce() -> Vec<AmxxMsgArg>,
) {
    let name = known_name(name);
    let Ok(mut core) = core_arc.try_lock() else {
        return;
    };
    if core.messages.quiet
        || core.messages.sent.len() == MAX_SENT
        || listeners(&core, HookPhase::Post, name).is_empty()
    {
        return;
    }
    let args = args();
    core.messages.sent.push((event(dest, name, &args), args));
}

/// With the game at hand: does what plugins asked for during a message, and tells of what was sent.
pub(in crate::server_host) fn catch_up(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let lock = || core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let (waiting, sent) = {
        let mut core = lock();
        let messages = &mut core.messages;
        if messages.quiet || (messages.waiting.is_empty() && messages.sent.is_empty()) {
            return;
        }
        messages.quiet = true;
        (
            std::mem::take(&mut messages.waiting),
            std::mem::take(&mut messages.sent),
        )
    };
    for Waiting { mod_id, ops, from } in waiting {
        apply_side_ops(
            core_arc,
            game.as_deref_mut(),
            eng,
            vec![(mod_id, ops, from)],
        );
    }
    for (ev, args) in sent {
        let mods = {
            let mut core = lock();
            let mods = listeners(&core, HookPhase::Post, &ev.str_args[0]);
            core.messages.current.push(Current {
                name: ev.str_args[0].clone(),
                args,
                changed: false,
                sent: true,
            });
            mods
        };
        let hook = (HookId::UserMessage, HookPhase::Post);
        dispatch_to(core_arc, game.as_deref_mut(), eng, hook, &ev, mods);
        lock().messages.current.pop();
    }
    lock().messages.quiet = false;
}

fn letter(arg: &AmxxMsgArg) -> u8 {
    match arg {
        AmxxMsgArg::Byte(_) => b'b',
        AmxxMsgArg::Char(_) => b'h',
        AmxxMsgArg::Short(_) | AmxxMsgArg::Entity(_) => b's',
        AmxxMsgArg::Long(_) => b'l',
        AmxxMsgArg::Angle(_) => b'a',
        AmxxMsgArg::Coord(_) => b'c',
        AmxxMsgArg::Str(_) => b't',
    }
}

impl Call<'_, '_> {
    /// Value `n` of a message as the field `letter` takes it.
    fn message_value(
        &self,
        letter: u8,
        value: &LiveValue,
        n: usize,
    ) -> Result<AmxxMsgArg, LiveError> {
        let wrong = |wanted: &str| LiveError::value(format!("value {n} must be {wanted}"));
        if letter == b't' {
            return match value {
                LiveValue::Text(text) if text.len() <= MAX_TEXT && !text.contains('\0') => {
                    Ok(AmxxMsgArg::Str(text.clone()))
                }
                _ => Err(wrong("a text of at most 511 bytes")),
            };
        }
        if matches!(letter, b'a' | b'c') {
            let number = match value {
                LiveValue::Int(x) => *x as f32,
                LiveValue::Float(x) => *x,
                _ => return Err(wrong("a number")),
            };
            // A coordinate has 13 bits before the point.
            return match letter {
                b'c' if number.abs() < 4096.0 => Ok(AmxxMsgArg::Coord(number)),
                b'a' if number.abs() <= 360.0 => Ok(AmxxMsgArg::Angle(number)),
                b'c' => Err(wrong("a coordinate below 4096")),
                _ => Err(wrong("an angle up to 360")),
            };
        }
        let number = match value {
            LiveValue::Int(x) => *x,
            LiveValue::Float(x) if x.fract() == 0.0 && x.abs() < 16_777_216.0 => *x as i64,
            LiveValue::Entity(x) => x & 0xffff,
            LiveValue::Text(name) if letter == b's' => match self.eng.model_index(name) {
                Some(index) => index.into(),
                None => return Err(wrong(&format!("precached, `{name}` is not"))),
            },
            _ => return Err(wrong("a whole number")),
        };
        let (range, arg) = match letter {
            b'b' => (-128..=255, AmxxMsgArg::Byte(number as u8)),
            b'h' => (-128..=255, AmxxMsgArg::Char(number as i8)),
            b's' => (-32768..=65535, AmxxMsgArg::Short(number as i16)),
            _ => (
                i32::MIN.into()..=u32::MAX.into(),
                AmxxMsgArg::Long(number as i32),
            ),
        };
        if !range.contains(&number) {
            let (from, to) = range.into_inner();
            return Err(wrong(&format!("a number from {from} to {to}")));
        }
        Ok(arg)
    }

    /// The bytes of a message, if the original client can read them.
    fn message_bytes(&self, name: &str, args: &[AmxxMsgArg]) -> Result<Vec<u8>, LiveError> {
        let payload = args_to_wire_payload(args);
        let checked = match engine_number(name) {
            None => msgcheck::check_user(name, &payload),
            Some(number) => {
                let model = |index| self.eng.model_name(index);
                let known = Known {
                    model: &model,
                    decals: self.eng.decal_count(),
                    entities: self.eng.entity_ids().last().map_or(0, |e| e.index.into()) + 1,
                };
                msgcheck::check_engine(number, &payload, &known)
            }
        };
        checked.map_err(|why| LiveError::value(format!("`{name}`: {why}")))?;
        Ok(payload)
    }

    /// The letters for `values` of a message; what a temporary entity has comes from its type.
    fn letters(&self, name: &str, values: &[LiveValue]) -> Result<Vec<u8>, LiveError> {
        let fields: Vec<String> = match engine_number(name) {
            None => msgcheck::user_fields(name)
                .map(String::from)
                .into_iter()
                .collect(),
            Some(svc::TEMP_ENTITY) => {
                let te_type = match values.first() {
                    Some(LiveValue::Int(x)) => u8::try_from(*x).ok(),
                    Some(LiveValue::Float(x)) => Some(*x as u8),
                    _ => None,
                };
                // Two types have a field more with some values: once without it, once with it.
                let of = |t: u8, x| {
                    msgcheck::engine_fields(svc::TEMP_ENTITY, &[&[t][..], &[x; 12]].concat())
                };
                te_type.map_or(Vec::new(), |t| {
                    [0, 2].into_iter().filter_map(|x| of(t, x)).collect()
                })
            }
            Some(number) => msgcheck::engine_fields(number, &[]).into_iter().collect(),
        };
        if fields.is_empty() {
            return Err(LiveError::value(format!("plugins cannot write `{name}`")));
        }
        let found = fields
            .iter()
            .find_map(|f| msgcheck::letters(f, values.len()));
        found.ok_or_else(|| {
            let (got, fields) = (values.len(), &fields[0]);
            LiveError::value(format!(
                "`{name}` has the values \"{fields}\", not {got} of them"
            ))
        })
    }

    /// Who gets a message: nobody named is everybody, a place is everybody who can see it or, with
    /// `heard`, hear it.
    fn receivers(
        &self,
        to: &LiveValue,
        reliable: bool,
        heard: bool,
    ) -> Result<Vec<MsgDest>, LiveError> {
        let player = |value: &LiveValue| match value {
            LiveValue::Entity(x)
                if (1..=i64::from(self.eng.max_clients())).contains(&(x & 0xffff)) =>
            {
                let slot = (x & 0xffff) as u8 - 1;
                Ok(if reliable {
                    MsgDest::One(slot)
                } else {
                    MsgDest::OneUnreliable(slot)
                })
            }
            _ => Err(LiveError::value(
                "`to` must be a player, several, a place or nothing",
            )),
        };
        match to {
            LiveValue::None if reliable => Ok(vec![MsgDest::All]),
            LiveValue::None => Ok(vec![MsgDest::Broadcast]),
            LiveValue::Vec3(_) if heard => Ok(vec![MsgDest::Pas(self.vec3(2)?)]),
            LiveValue::Vec3(_) => Ok(vec![MsgDest::Pvs(self.vec3(2)?)]),
            LiveValue::List(all) => all.iter().map(player).collect(),
            one => Ok(vec![player(one)?]),
        }
    }

    /// `message_send(name, values, to, reliable, heard, hooks)`
    fn message_send(&mut self) -> Answer {
        let name = self.text(0)?;
        let mut values = Vec::new();
        match self.arg(1) {
            LiveValue::None => {}
            // Three numbers in a row are a place, in Python also when they are the whole list.
            LiveValue::Vec3(v) => values.extend(v.map(LiveValue::Float)),
            LiveValue::List(all) => {
                for value in all {
                    match value {
                        LiveValue::Vec3(v) => values.extend(v.map(LiveValue::Float)),
                        value => values.push(value.clone()),
                    }
                }
            }
            _ => return Err(self.wrong(1, "a list")),
        }
        let letters = self.letters(&name, &values)?;
        let args = letters.iter().zip(&values).enumerate();
        let args = args.map(|(at, (letter, value))| self.message_value(*letter, value, at + 1));
        let args = args.collect::<Result<Vec<_>, _>>()?;
        let payload = self.message_bytes(&name, &args)?;
        let (reliable, heard) = (
            *self.arg(3) == LiveValue::None || self.yes(3)?,
            self.yes(4)?,
        );
        let hooks = self.yes(5)?;
        for dest in self.receivers(self.arg(2), reliable, heard)? {
            let sent = match (engine_number(&name), hooks) {
                (Some(number), true) => {
                    self.eng.send_engine_message(dest, number, &payload);
                    true
                }
                (Some(number), false) => {
                    self.eng
                        .send_engine_message_unhooked(dest, number, &payload);
                    true
                }
                (None, true) => self.eng.send_raw_usermsg(dest, &name, &payload),
                (None, false) => self.eng.send_raw_usermsg_unhooked(dest, &name, &payload),
            };
            if !sent {
                return Err(LiveError::value(format!(
                    "the game has no message `{name}`"
                )));
            }
            if matches!(name.as_str(), "ShowMenu" | "VGUIMenu") {
                // Nobody heard of the message.
                if !hooks || self.asking() {
                    note_menu(self.core, self.eng, dest);
                }
                if name == "ShowMenu" {
                    for slot in open_menu::slots(self.eng.receivers(dest)) {
                        leave_menu_of_game(self.game.as_deref_mut(), self.eng, slot);
                    }
                }
            }
        }
        Ok(LiveValue::None)
    }

    /// `message_only(name)`: the hook `user_message` of the plugin is for this one too, or for all.
    fn message_only(&mut self) -> Answer {
        let name = match self.arg(0) {
            LiveValue::None => None,
            _ => Some(self.text(0)?),
        };
        if let Some(name) = &name
            && engine_number(name).is_none()
            && self.eng.usermsg_registry().id_for_name(name).is_none()
        {
            return Err(LiveError::value(format!(
                "the game has no message `{name}`"
            )));
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let hook = HookId::UserMessage;
        core.hooks.want(self.mod_id, hook, name.as_deref());
        Ok(LiveValue::None)
    }

    /// `class_only(hook, class)`: the hook of the plugin is for entities of this class too, or for
    /// all.
    fn class_only(&mut self) -> Answer {
        let hook = HookId::from_name(&self.text(0)?).filter(|hook| CLASS_HOOKS.contains(hook));
        let hook = hook.ok_or_else(|| self.wrong(0, "a hook about entities"))?;
        let class = match self.arg(1) {
            LiveValue::None => None,
            _ => Some(self.text(1)?),
        };
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.hooks.want(self.mod_id, hook, class.as_deref());
        Ok(LiveValue::None)
    }

    /// `message_args()`: the values of the message the hook is about.
    fn message_args(&mut self) -> Answer {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let current = core.messages.current.last();
        current.map(|c| to_live(&c.args)).ok_or_else(no_message)
    }

    /// `message_set(index, value)`
    fn message_set(&mut self) -> Answer {
        let at = usize::try_from(self.int(0)?).map_err(|_| self.wrong(0, "a place in the list"))?;
        let (name, mut args) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            let current = core.messages.current.last().filter(|c| !c.sent);
            let current = current.ok_or_else(no_message)?;
            (current.name.clone(), current.args.clone())
        };
        let Some(arg) = args.get_mut(at) else {
            let count = args.len();
            return Err(LiveError::value(format!(
                "`{name}` has {count} values here"
            )));
        };
        *arg = self.message_value(letter(arg), self.arg(1), at + 1)?;
        self.message_bytes(&name, &args)?;
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(current) = core.messages.current.last_mut() {
            current.args = args;
            current.changed = true;
        }
        Ok(LiveValue::None)
    }
}

fn no_message() -> LiveError {
    LiveError::Now(
        "only in the hook `user_message`, and to change something only before the message is sent"
            .to_string(),
    )
}
