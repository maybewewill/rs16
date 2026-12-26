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
    /// How many calls of plugins the answers to answers have led to since the game was at hand.
    echoes: usize,
    /// How many messages plugins are asked about.
    asking: u32,
    /// What plugins send when they are told of a message is not told of again, or two plugins that
    /// answer each other would never end.
    quiet: bool,
}

struct Waiting {
    mod_id: String,
    ops: Vec<EngineOp>,
    causes: Vec<String>,
}

/// As [`MAX_HOOK_CHAIN`], for answers that other plugins answer.
const MAX_ECHOES: usize = MAX_HOOK_CHAIN as usize;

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
        self.waiting.push(Waiting {
            mod_id: mod_id.to_string(),
            ops,
            causes: with(&self.causes, mod_id),
        });
    }
}

fn with(causes: &[String], mod_id: &str) -> Vec<String> {
    let others = causes.iter().filter(|cause| *cause != mod_id).cloned();
    others.chain([mod_id.to_string()]).collect()
}

/// Whom to ask about something, without those who are the cause of it. The second value is for
/// [`stop_asking`].
fn start_asking(
    core: &mut ServerModHostCore,
    hook: HookId,
    mut mods: Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let outer = core.messages.causes.clone();
    // A plugin that does it at once, inside of such a hook.
    if core.messages.asking()
        && let Some(cause) = &core.acting
    {
        core.messages.causes = with(&outer, cause);
    }
    let messages = &mut core.messages;
    messages.asking += 1;
    mods.retain(|id| !messages.causes.contains(id));
    if messages.causes.len() > 1 {
        messages.echoes += mods.len();
        if messages.echoes > MAX_ECHOES {
            mods.clear();
            core.tell_chain(hook);
        }
    }
    (mods, outer)
}

fn stop_asking(core: &mut ServerModHostCore, outer: Vec<String>) {
    core.messages.asking -= 1;
    core.messages.causes = outer;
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
    let (mods, outer) = {
        // Taken when the host itself sends something in the middle of its own work.
        let Ok(mut core) = core_arc.try_lock() else {
            return Told::Pass;
        };
        if core.messages.quiet {
            return Told::Pass;
        }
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
    stop_asking(&mut core, outer);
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
    let (mods, outer) = start_asking(&mut core, hook, mods);
    drop(core);
    let result = dispatch_to(core_arc, None, eng, (hook, phase), ev, mods);
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    stop_asking(&mut core, outer);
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
        messages.echoes = 0;
        (
            std::mem::take(&mut messages.waiting),
            std::mem::take(&mut messages.sent),
        )
    };
    for Waiting {
        mod_id,
        ops,
        causes,
    } in waiting
    {
        lock().messages.causes = causes;
        apply_ops_core(core_arc, game.as_deref_mut(), eng, &mod_id, ops);
        lock().messages.causes.clear();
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
