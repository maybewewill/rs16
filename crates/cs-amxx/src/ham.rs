//! Ham Sandwich: hooks on the functions of the game's entities, what they take and return, and
//! `ExecuteHam`. Types and errors are those of the module's `hook_native.cpp` and
//! `DataHandler.cpp`.

use cs_engine::{EngineApi, EntTrace};
use glam::Vec3;

use crate::fakemeta::store_ent_trace;
use crate::natives::{
    AmxxCsHooks, AmxxHostState, AmxxNativeDispatch, HAM_IGNORED, HAM_OVERRIDE, HAM_SUPERCEDE,
    HamFunction, read_amx_vec3, write_amx_vec3,
};
use crate::natives_modules::csw_to_weapon_name;
use crate::plugins::{Arg, call_from_host};
use crate::runtime::AmxxRuntime;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;
type Dispatch<'a, 'b> = AmxxNativeDispatch<'a, 'b>;

/// A parameter or the result of a function of the game.
#[derive(Debug, Clone, PartialEq)]
pub enum HamValue {
    /// The function returns nothing.
    None,
    Int(i32),
    Float(f32),
    Vector(Vec3),
    Text(String),
    /// -1: none.
    Entity(i32),
    /// A handle of `create_tr2`, or 0 for the trace of the shot that runs.
    Trace(i32),
    /// A handle of `CreateHamItemInfo`.
    ItemInfo(i32),
}

/// `ItemInfo` of the game: what a weapon says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HamItemInfo {
    pub slot: i32,
    pub position: i32,
    pub ammo1: String,
    pub max_ammo1: i32,
    pub ammo2: String,
    pub max_ammo2: i32,
    pub name: String,
    pub max_clip: i32,
    pub id: i32,
    pub flags: i32,
    pub weight: i32,
}

/// The parameters after the entity itself, and the result: `i`nteger, `f`loat, `v`ector,
/// `s`tring, `e`ntity, `t`race, i`n`fo of an item, `-` nothing.
fn signature(function: HamFunction) -> (&'static str, char) {
    use HamFunction::*;
    match function {
        Keyvalue | ItemHolster => ("i", '-'),
        DeathNotice | Touch | Blocked | ItemAttachToPlayer | CsPlayerOnTouchingWeapon => ("e", '-'),
        TraceAttack => ("efvti", '-'),
        TakeDamage => ("eefi", 'i'),
        TakeHealth => ("fi", 'i'),
        Killed => ("ei", '-'),
        TraceBleed => ("fvti", '-'),
        AddPoints | AddPointsToTeam | CsWeaponSendWeaponAnim => ("ii", '-'),
        IsTriggered
        | AddPlayerItem
        | RemovePlayerItem
        | ItemAddToPlayer
        | ItemAddDuplicate
        | ItemUpdateClientData
        | WeaponExtractAmmo
        | WeaponExtractClipAmmo => ("e", 'i'),
        GiveAmmo => ("isi", 'i'),
        Use => ("eeif", '-'),
        WeaponSendWeaponAnim => ("iii", '-'),
        CsPlayerBlind => ("fffi", '-'),
        TeamId => ("", 's'),
        Respawn | ItemGetWeaponPtr => ("", 'e'),
        Center | EyePosition | EarPosition | PlayerGetGunPosition => ("", 'v'),
        BodyTarget => ("v", 'v'),
        CsPlayerGetAutoaimVector => ("f", 'v'),
        CsItemGetMaxSpeed => ("", 'f'),
        ItemGetItemInfo => ("n", 'i'),
        ObjectCaps
        | Classify
        | BloodColor
        | GetToggleState
        | IsAlive
        | IsPlayer
        | PlayerShouldFadeOnDeath
        | ItemCanDeploy
        | ItemDeploy
        | ItemCanHolster
        | ItemPrimaryAmmoIndex
        | ItemSecondaryAmmoIndex
        | ItemItemSlot
        | WeaponAddWeapon
        | WeaponPlayEmptySound
        | WeaponIsUsable
        | WeaponShouldWeaponIdle
        | WeaponUseDecrement
        | CsItemCanDrop
        | CsPlayerIsBot
        | CsItemIsWeapon => ("", 'i'),
        Spawn
        | Precache
        | Activate
        | SetObjectCollisionBox
        | Think
        | PlayerJump
        | PlayerDuck
        | PlayerPreThink
        | PlayerPostThink
        | PlayerImpulseCommands
        | PlayerUpdateClientData
        | ItemUpdateItemInfo
        | ItemPreFrame
        | ItemPostFrame
        | ItemDrop
        | ItemKill
        | WeaponResetEmptySound
        | WeaponPrimaryAttack
        | WeaponSecondaryAttack
        | WeaponReload
        | WeaponWeaponIdle
        | WeaponRetireWeapon
        | CsRestart
        | CsRoundRespawn
        | CsPlayerResetMaxSpeed => ("", '-'),
    }
}

impl HamValue {
    /// What a function returns before anybody has said anything.
    fn empty(kind: char) -> Self {
        match kind {
            'i' => Self::Int(0),
            'f' => Self::Float(0.0),
            'v' => Self::Vector(Vec3::ZERO),
            's' => Self::Text(String::new()),
            'e' => Self::Entity(-1),
            't' => Self::Trace(0),
            'n' => Self::ItemInfo(0),
            _ => Self::None,
        }
    }

    /// A plain number as the kind the function takes.
    fn from_cell(kind: char, cell: i32) -> Self {
        match kind {
            'f' => Self::Float(f32::from_bits(cell as u32)),
            'e' => Self::Entity(cell),
            't' => Self::Trace(cell),
            'n' => Self::ItemInfo(cell),
            _ => Self::Int(cell),
        }
    }

    /// The number a plugin gets; 0 for what does not fit into one.
    fn cell(&self) -> i32 {
        match self {
            Self::Int(v) | Self::Entity(v) | Self::Trace(v) | Self::ItemInfo(v) => *v,
            Self::Float(v) => v.to_bits() as i32,
            Self::None | Self::Vector(_) | Self::Text(_) => 0,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::None => "void",
            Self::Int(_) => "integer",
            Self::Float(_) => "float",
            Self::Vector(_) => "vector",
            Self::Text(_) => "string",
            Self::Entity(_) => "entity",
            Self::Trace(_) => "traceresult",
            Self::ItemInfo(_) => "iteminfo",
        }
    }

    /// Traces and item infos are handles: the module treats them as integers too.
    fn same_kind(&self, other: &Self) -> bool {
        let number = |v: &Self| matches!(v, Self::Int(_) | Self::Trace(_) | Self::ItemInfo(_));
        (number(self) && number(other))
            || std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn expect(&self, wanted: &Self) -> Result<(), AmxError> {
        if *self == Self::None {
            return Err(AmxError::Native("Data pointer is NULL!".into()));
        }
        if !self.same_kind(wanted) {
            let text = format!("Wrong data type (data is of type {})", self.kind());
            return Err(AmxError::Native(text));
        }
        Ok(())
    }

    fn put(&mut self, new: Self) -> Result<(), AmxError> {
        self.expect(&new)?;
        *self = match self {
            Self::Trace(_) => Self::Trace(new.cell()),
            Self::ItemInfo(_) => Self::ItemInfo(new.cell()),
            _ => new,
        };
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct HamArg {
    value: HamValue,
    /// The entity number hooks are given. `SetHamParamEntity` changes only what the game gets.
    shown: i32,
}

impl HamArg {
    fn new(value: HamValue) -> Self {
        let shown = value.cell();
        Self { value, shown }
    }

    fn arg(&self) -> Arg {
        match &self.value {
            HamValue::Vector(v) => {
                Arg::Cells(v.to_array().map(|f| f.to_bits() as i32).to_vec(), None)
            }
            HamValue::Text(s) => Arg::text(s.as_bytes(), None),
            HamValue::Entity(_) => Arg::Cell(self.shown),
            v => Arg::Cell(v.cell()),
        }
    }
}

/// A function of the game whose hooks run now.
#[derive(Debug, Clone)]
struct HamFrame {
    function: HamFunction,
    /// The strongest `HAM_*` result so far.
    status: i32,
    /// What the hooks set.
    set: HamValue,
    /// What the game's own function returned.
    original: HamValue,
    args: Vec<HamArg>,
}

impl HamFrame {
    fn new(function: HamFunction, args: Vec<HamValue>) -> Self {
        let empty = HamValue::empty(signature(function).1);
        Self {
            function,
            status: 0,
            set: empty.clone(),
            original: empty,
            args: args.into_iter().map(HamArg::new).collect(),
        }
    }

    fn values(&self) -> Vec<HamValue> {
        self.args.iter().map(|a| a.value.clone()).collect()
    }
}

/// The parts of the host state that are about Ham functions.
#[derive(Debug, Default)]
pub(crate) struct HamState {
    /// The innermost last.
    frames: Vec<HamFrame>,
    /// What the hooks before a function decided, for the hooks after it: the game asks for both
    /// one by one. One place for each function and entity.
    waiting: Vec<HamFrame>,
    items: std::collections::BTreeMap<i32, HamItemInfo>,
    next_item: i32,
}

impl AmxxHostState {
    fn ham_hooks_of(
        &self,
        function: HamFunction,
        classname: &str,
        post: bool,
    ) -> Vec<(usize, String)> {
        self.ham_hooks
            .iter()
            .filter(|h| {
                h.enabled
                    && h.function == Some(function)
                    && h.post == post
                    && h.classname == classname
            })
            .map(|h| (h.plugin_idx, h.callback.clone()))
            .collect()
    }

    /// The frame of the hooks that run; `stack` is the module's name for what is empty.
    fn ham_frame(&mut self, stack: &str) -> Result<&mut HamFrame, AmxError> {
        self.ham
            .frames
            .last_mut()
            .ok_or_else(|| AmxError::Native(format!("{stack} is empty!")))
    }

    fn ham_args(&self) -> Vec<Arg> {
        let frame = self.ham.frames.last();
        frame.map_or_else(Vec::new, |f| f.args.iter().map(HamArg::arg).collect())
    }

    fn ham_answer(&mut self, answer: Option<i32>) {
        if let (Some(frame), Some(answer)) = (self.ham.frames.last_mut(), answer) {
            frame.status = frame.status.max(answer);
        }
    }

    fn ham_item(&mut self, handle: i32) -> Result<&mut HamItemInfo, AmxError> {
        if handle == 0 {
            return Err(AmxError::Native("Null iteminfo handle provided.".into()));
        }
        let unknown = || AmxError::Native(format!("Invalid iteminfo handle {handle}"));
        self.ham.items.get_mut(&handle).ok_or_else(unknown)
    }
}

/// A function the game itself calls, as its hooks see it.
#[derive(Debug, Clone)]
pub struct HamCall<'a> {
    pub function: HamFunction,
    pub classname: &'a str,
    /// The entity first.
    pub args: Vec<HamValue>,
    /// What the shot met, for a function that takes a trace (its handle is 0).
    pub trace: Option<EntTrace>,
    /// `Some` after the function: what it returned.
    pub returned: Option<i32>,
}

impl<'a> HamCall<'a> {
    /// A call without a trace, before the function has run.
    pub fn new(function: HamFunction, classname: &'a str, args: Vec<HamValue>) -> Self {
        Self {
            function,
            classname,
            args,
            trace: None,
            returned: None,
        }
    }

    pub fn returned(self, value: i32) -> Self {
        Self {
            returned: Some(value),
            ..self
        }
    }
}

/// What the hooks made of a [`HamCall`].
#[derive(Debug, Clone)]
pub struct HamAnswer {
    /// The strongest `HAM_*` result.
    pub status: i32,
    /// The parameters as the hooks left them.
    pub args: Vec<HamValue>,
    /// The trace, when a hook changed it.
    pub trace: Option<EntTrace>,
    /// What the function returns instead, when a hook says so.
    pub result: Option<i32>,
}

impl HamAnswer {
    fn untouched(args: Vec<HamValue>) -> Self {
        Self {
            status: HAM_IGNORED,
            args,
            trace: None,
            result: None,
        }
    }

    /// The game's own function must not run.
    pub fn stops(&self) -> bool {
        self.status >= HAM_SUPERCEDE
    }

    /// Parameter `at`, the entity itself being 0, when it is a number.
    pub fn number(&self, at: usize) -> i32 {
        self.args.get(at).map_or(0, HamValue::cell)
    }
}

impl AmxxRuntime {
    /// Whether a plugin asks for `function` of any class.
    pub fn hooks_ham(&self, function: HamFunction) -> bool {
        let mut hooks = self.state.ham_hooks.iter();
        hooks.any(|h| h.enabled && h.function == Some(function))
    }

    /// Runs the hooks before a function of the game, or those after it when
    /// [`HamCall::returned`] is set. When the hooks before it forbid the function, those after
    /// it run at once, as in the original.
    pub fn ham_call(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        call: HamCall<'_>,
    ) -> HamAnswer {
        let HamCall {
            function,
            classname,
            args,
            trace,
            returned,
        } = call;
        let post = returned.is_some();
        if self.state.ham_hooks.is_empty() {
            return HamAnswer::untouched(args);
        }
        let entity = args.first().map_or(0, HamValue::cell);
        let waiting = &mut self.state.ham.waiting;
        let before = waiting
            .iter()
            .position(|f| {
                f.function == function && f.args.first().is_some_and(|a| a.shown == entity)
            })
            .map(|i| waiting.swap_remove(i));
        let matching = self.state.ham_hooks_of(function, classname, post);
        let after = !post
            && !self
                .state
                .ham_hooks_of(function, classname, true)
                .is_empty();
        if matching.is_empty() {
            return HamAnswer::untouched(args);
        }
        let mut frame = HamFrame::new(function, args);
        if let Some(value) = returned {
            match &mut frame.original {
                HamValue::Int(v) | HamValue::Entity(v) => *v = value,
                _ => {}
            }
        }
        if let (true, Some(before)) = (post, before) {
            frame.status = before.status;
            frame.set = before.set;
            for (arg, old) in frame.args.iter_mut().zip(before.args) {
                if matches!(arg.value, HamValue::Entity(_)) {
                    arg.shown = old.shown;
                }
            }
        }
        if let Some(trace) = &trace {
            store_ent_trace(self.state.fakemeta.trace_mut(0), trace);
        }
        let shot = self.state.fakemeta.trace_ref(0).clone();
        let mut highest = HAM_IGNORED;
        self.state.ham.frames.push(frame);
        for (plugin, callback) in matching {
            let mut args = self.state.ham_args();
            let answer = call_from_host(
                &mut self.plugins,
                &mut self.state,
                eng,
                hooks,
                plugin,
                &callback,
                &mut args,
            );
            highest = highest.max(answer.unwrap_or(HAM_IGNORED));
            self.state.ham_answer(answer);
        }
        let Some(frame) = self.state.ham.frames.pop() else {
            return HamAnswer::untouched(Vec::new());
        };
        let given = frame.args.iter().find_map(|a| match a.value {
            HamValue::Trace(handle) => Some(self.state.fakemeta.trace_ref(handle)),
            _ => None,
        });
        let changed = given.filter(|given| trace.is_some() && **given != shot);
        let mut answer = HamAnswer {
            status: highest,
            args: frame.values(),
            trace: changed.map(|given| given.to_trace(eng)),
            result: match frame.set {
                HamValue::Int(v) | HamValue::Entity(v) if frame.status >= HAM_OVERRIDE => Some(v),
                _ => None,
            },
        };
        if after {
            self.state.ham.waiting.push(frame);
            if answer.stops() {
                let call = HamCall::new(function, classname, answer.args.clone()).returned(0);
                answer.result = self.ham_call(eng, hooks, call).result;
            }
        }
        answer
    }

    /// [`Self::ham_call`] for functions that take plain numbers, the entity first, and give
    /// nothing back. The strongest `HAM_*` result.
    pub(crate) fn dispatch_ham(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        function: HamFunction,
        classname: &str,
        post: bool,
        args: &[i32],
    ) -> i32 {
        if self.state.ham_hooks.is_empty() {
            return HAM_IGNORED;
        }
        let kinds = std::iter::once('e').chain(signature(function).0.chars());
        let kinds = kinds.chain(std::iter::repeat('i'));
        let args = args.iter().zip(kinds);
        let args = args
            .map(|(&c, kind)| HamValue::from_cell(kind, c))
            .collect();
        let call = HamCall::new(function, classname, args);
        let call = if post { call.returned(0) } else { call };
        self.ham_call(eng, hooks, call).status
    }
}

fn run_hooks(
    d: &mut Dispatch<'_, '_>,
    vm: &mut PawnVm,
    function: HamFunction,
    classname: &str,
    post: bool,
) {
    for (plugin, callback) in d.state.ham_hooks_of(function, classname, post) {
        let mut args = d.state.ham_args();
        let answer = d.call_public(vm, plugin, &callback, &mut args);
        d.state.ham_answer(answer);
    }
}

/// Calls the game's own function; `args[0]` is the entity.
fn call_game(
    d: &mut Dispatch<'_, '_>,
    function: HamFunction,
    args: &[HamValue],
) -> Result<HamValue, AmxError> {
    use HamFunction::*;
    let entity = args[0].cell();
    let nobody = || AmxError::Native(format!("Invalid entity {entity}"));
    let index = u16::try_from(entity).map_err(|_| nobody())?;
    match function {
        // What `CBaseEntity` and `CBasePlayer` answer comes from the entity's variables alone.
        // Nothing here deflects the aim: `sv_aim` is off in the original as well.
        Center | EyePosition | EarPosition | PlayerGetGunPosition | CsPlayerGetAutoaimVector => {
            let v = d.resolve_edict(entity).and_then(|e| d.eng.ent(e));
            let v = v.ok_or_else(nobody)?;
            Ok(HamValue::Vector(match function {
                Center => (v.absmax + v.absmin) * 0.5,
                CsPlayerGetAutoaimVector => {
                    cs_pm::pm::math::angle_vectors(v.v_angle + v.punchangle).0
                }
                _ => v.origin + v.view_ofs,
            }))
        }
        TeamId => {
            let team = d.hooks.ent_text(index, "m_szTeamName", 0);
            Ok(HamValue::Text(team.unwrap_or_default()))
        }
        ItemGetItemInfo => {
            let held = d.held_weapon(entity);
            let info = held.and_then(|(_, id)| d.hooks.weapon_item_info(id));
            let Some(info) = info else {
                return Ok(HamValue::Int(0));
            };
            *d.state.ham_item(args[1].cell())? = info;
            Ok(HamValue::Int(1))
        }
        _ => {
            let trace = args.iter().find_map(|a| match a {
                HamValue::Trace(handle) => {
                    Some(d.state.fakemeta.trace_ref(*handle).to_trace(d.eng))
                }
                _ => None,
            });
            if let Some(answer) =
                d.hooks
                    .run_ham(function, index, d.eng, &args[1..], trace.as_ref())
            {
                return Ok(answer);
            }
            if matches!(signature(function).1, 'v' | 's' | 'f') {
                let text = format!("The game cannot run Ham function {} now", function as i32);
                return Err(AmxError::Native(text));
            }
            let cells: Vec<i32> = args[1..].iter().map(HamValue::cell).collect();
            let answer = d.hooks.execute_ham(function, index, d.eng, &cells);
            Ok(HamValue::Int(answer))
        }
    }
}

fn execute(d: &mut Dispatch<'_, '_>, vm: &mut PawnVm, p: i32, hooked: bool) -> Res {
    let argc = vm.param_count(p)?;
    let Ok(function) = HamFunction::try_from(vm.param(p, 1)?) else {
        return Ok(0);
    };
    let entity = vm.param(p, 2)?;
    if u16::try_from(entity).is_err() {
        return Ok(0);
    }
    let (kinds, ret) = signature(function);
    // Results that are no numbers go into the last parameters.
    let out = 3 + kinds.len();
    let expected = out - 1
        + match ret {
            'v' | 'f' => 1,
            's' => 2,
            _ => 0,
        };
    if argc < expected {
        let text = format!("Bad arg count.  Expected {expected}, got {argc}.");
        return Err(AmxError::Native(text));
    }
    let mut args = vec![HamValue::Entity(entity)];
    for (i, kind) in (3..).zip(kinds.chars()) {
        args.push(match kind {
            'v' => HamValue::Vector(read_amx_vec3(vm, vm.param(p, i)?)?),
            's' => HamValue::Text(vm.param_string(p, i)?),
            _ => HamValue::from_cell(kind, vm.arg(p, i)?),
        });
        match args.last() {
            Some(HamValue::ItemInfo(0)) => {
                return Err(AmxError::Native("Null ItemInfo handle!".into()));
            }
            Some(HamValue::Trace(handle)) => check_trace(d, *handle)?,
            _ => {}
        }
    }

    let answer = if hooked {
        let classname = d
            .held_weapon(entity)
            .and_then(|(_, id)| csw_to_weapon_name(i32::from(id)))
            .map(str::to_string)
            .or_else(|| {
                let v = d.resolve_edict(entity).and_then(|e| d.eng.ent(e))?;
                Some(v.classname.clone())
            })
            .unwrap_or_else(|| "player".to_string());
        d.state.ham.frames.push(HamFrame::new(function, args));
        let done = run_with_hooks(d, vm, function, &classname);
        let frame = d.state.ham.frames.pop();
        done?;
        match frame {
            Some(f) if f.status >= HAM_OVERRIDE => f.set,
            Some(f) => f.original,
            None => HamValue::None,
        }
    } else {
        call_game(d, function, &args)?
    };
    match (ret, answer) {
        ('-', _) => Ok(1),
        (_, HamValue::Vector(v)) => {
            write_amx_vec3(vm, vm.param(p, out)?, v)?;
            Ok(1)
        }
        (_, HamValue::Float(v)) => {
            vm.write_cell(vm.param(p, out)?, v.to_bits() as i32)?;
            Ok(1)
        }
        (_, HamValue::Text(s)) => {
            let max = vm.arg(p, out + 1)?;
            put_text(vm, vm.param(p, out)?, &s, max)
        }
        (_, v) => Ok(v.cell()),
    }
}

/// The hooks before, the game's function unless one of them forbids it, the hooks after.
fn run_with_hooks(
    d: &mut Dispatch<'_, '_>,
    vm: &mut PawnVm,
    function: HamFunction,
    classname: &str,
) -> Result<(), AmxError> {
    run_hooks(d, vm, function, classname, false);
    let frame = d.state.ham_frame("ReturnStack")?;
    if frame.status < HAM_SUPERCEDE {
        let args = frame.values();
        let answer = call_game(d, function, &args)?;
        let frame = d.state.ham_frame("ReturnStack")?;
        if frame.original.expect(&answer).is_ok() {
            frame.original.put(answer)?;
        } else if let HamValue::Entity(e) = &mut frame.original {
            *e = answer.cell();
        }
    }
    run_hooks(d, vm, function, classname, true);
    Ok(())
}

/// The number of characters written.
fn put_text(vm: &mut PawnVm, address: i32, text: &str, max: i32) -> Res {
    let max = usize::try_from(max).unwrap_or(0);
    Ok(vm.set_amx_string(address, text, max)? as i32)
}

fn check_trace(d: &Dispatch<'_, '_>, handle: i32) -> Result<(), AmxError> {
    if handle == 0 || d.state.fakemeta.traces.contains_key(&handle) {
        return Ok(());
    }
    let text = format!("Invalid traceresult handle {handle}");
    Err(AmxError::Native(text))
}

fn set_return(s: &mut AmxxHostState, new: HamValue) -> Res {
    s.ham_frame("ReturnStack")?.set.put(new)?;
    Ok(1)
}

fn get_return(
    s: &mut AmxxHostState,
    wanted: &HamValue,
    original: bool,
) -> Result<HamValue, AmxError> {
    let value = if original {
        &s.ham_frame("OrigReturnStack")?.original
    } else {
        &s.ham_frame("ReturnStack")?.set
    };
    value.expect(wanted)?;
    Ok(value.clone())
}

fn get_cell(
    s: &mut AmxxHostState,
    vm: &mut PawnVm,
    p: i32,
    wanted: &HamValue,
    original: bool,
) -> Res {
    let value = get_return(s, wanted, original)?;
    vm.write_cell(vm.param(p, 1)?, value.cell())?;
    Ok(1)
}

fn get_vector(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, original: bool) -> Res {
    if let HamValue::Vector(v) = get_return(s, &HamValue::Vector(Vec3::ZERO), original)? {
        write_amx_vec3(vm, vm.param(p, 1)?, v)?;
    }
    Ok(1)
}

fn get_string(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, original: bool) -> Res {
    if let HamValue::Text(text) = get_return(s, &HamValue::Text(String::new()), original)? {
        put_text(vm, vm.param(p, 1)?, &text, vm.param(p, 2)?)?;
    }
    Ok(1)
}

fn param<'a>(s: &'a mut AmxxHostState, vm: &PawnVm, p: i32) -> Result<&'a mut HamArg, AmxError> {
    let which = vm.param(p, 1)?;
    let args = &mut s.ham_frame("ParamStack")?.args;
    let count = args.len();
    let at = usize::try_from(which).ok().and_then(|w| w.checked_sub(1));
    at.and_then(|i| args.get_mut(i)).ok_or_else(|| {
        let text = format!("Invalid parameter number, got {which}, expected {count}");
        AmxError::Native(text)
    })
}

fn set_param(s: &mut AmxxHostState, vm: &PawnVm, p: i32, new: HamValue) -> Res {
    param(s, vm, p)?.value.put(new)?;
    Ok(1)
}

const NO_NUMBER: HamValue = HamValue::Int(0);
const NO_FLOAT: HamValue = HamValue::Float(0.0);
const NO_ENTITY: HamValue = HamValue::Entity(0);

/// `HamItemInfo` of `ham_const.inc`: the members that are numbers.
fn item_number(item: &mut HamItemInfo, which: i32) -> Option<&mut i32> {
    Some(match which {
        0 => &mut item.slot,
        1 => &mut item.position,
        3 => &mut item.max_ammo1,
        5 => &mut item.max_ammo2,
        7 => &mut item.max_clip,
        8 => &mut item.id,
        9 => &mut item.flags,
        10 => &mut item.weight,
        _ => return None,
    })
}

/// `HamItemInfo` of `ham_const.inc`: the members that are text.
fn item_text(item: &mut HamItemInfo, which: i32) -> Option<&mut String> {
    Some(match which {
        2 => &mut item.ammo1,
        4 => &mut item.ammo2,
        6 => &mut item.name,
        _ => return None,
    })
}

fn unknown_member(which: i32) -> AmxError {
    AmxError::Native(format!("Unknown ItemInfo type {which}"))
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("ExecuteHam", |d, vm, p| execute(d, vm, p, false)),
    ("ExecuteHamB", |d, vm, p| execute(d, vm, p, true)),
];

pub(crate) const STATE_NATIVES: &[(&str, StateFn)] = &[
    ("GetHamReturnStatus", |s, _, _| {
        Ok(s.ham_frame("ReturnStack")?.status)
    }),
    ("SetHamReturnInteger", |s, vm, p| {
        set_return(s, HamValue::Int(vm.param(p, 1)?))
    }),
    ("SetHamReturnFloat", |s, vm, p| {
        set_return(s, HamValue::Float(vm.param_f32(p, 1)?))
    }),
    ("SetHamReturnEntity", |s, vm, p| {
        set_return(s, HamValue::Entity(vm.param(p, 1)?))
    }),
    ("SetHamReturnVector", |s, vm, p| {
        set_return(s, HamValue::Vector(read_amx_vec3(vm, vm.param(p, 1)?)?))
    }),
    ("SetHamReturnString", |s, vm, p| {
        set_return(s, HamValue::Text(vm.param_string(p, 1)?))
    }),
    ("GetHamReturnInteger", |s, vm, p| {
        get_cell(s, vm, p, &NO_NUMBER, false)
    }),
    ("GetHamReturnFloat", |s, vm, p| {
        get_cell(s, vm, p, &NO_FLOAT, false)
    }),
    ("GetHamReturnEntity", |s, vm, p| {
        get_cell(s, vm, p, &NO_ENTITY, false)
    }),
    ("GetHamReturnVector", |s, vm, p| get_vector(s, vm, p, false)),
    ("GetHamReturnString", |s, vm, p| get_string(s, vm, p, false)),
    ("GetOrigHamReturnInteger", |s, vm, p| {
        get_cell(s, vm, p, &NO_NUMBER, true)
    }),
    ("GetOrigHamReturnFloat", |s, vm, p| {
        get_cell(s, vm, p, &NO_FLOAT, true)
    }),
    ("GetOrigHamReturnEntity", |s, vm, p| {
        get_cell(s, vm, p, &NO_ENTITY, true)
    }),
    ("GetOrigHamReturnVector", |s, vm, p| {
        get_vector(s, vm, p, true)
    }),
    ("GetOrigHamReturnString", |s, vm, p| {
        get_string(s, vm, p, true)
    }),
    ("SetHamParamInteger", |s, vm, p| {
        set_param(s, vm, p, HamValue::Int(vm.param(p, 2)?))
    }),
    ("SetHamParamFloat", |s, vm, p| {
        set_param(s, vm, p, HamValue::Float(vm.param_f32(p, 2)?))
    }),
    ("SetHamParamVector", |s, vm, p| {
        set_param(
            s,
            vm,
            p,
            HamValue::Vector(read_amx_vec3(vm, vm.param(p, 2)?)?),
        )
    }),
    ("SetHamParamString", |s, vm, p| {
        set_param(s, vm, p, HamValue::Text(vm.param_string(p, 2)?))
    }),
    ("SetHamParamEntity", |s, vm, p| {
        set_param(s, vm, p, HamValue::Entity(vm.param(p, 2)?))
    }),
    ("SetHamParamEntity2", |s, vm, p| {
        let new = vm.param(p, 2)?;
        let arg = param(s, vm, p)?;
        arg.value.put(HamValue::Entity(new))?;
        arg.shown = new;
        Ok(1)
    }),
    ("SetHamParamTraceResult", |s, vm, p| {
        let new = vm.param(p, 2)?;
        if new != 0 && !s.fakemeta.traces.contains_key(&new) {
            let text = format!("Invalid traceresult handle {new}");
            return Err(AmxError::Native(text));
        }
        let arg = param(s, vm, p)?;
        // The shot that runs has the handle 0 here; the original has no such handle.
        if new == 0 && arg.value != HamValue::Trace(0) {
            return Err(AmxError::Native("Null traceresult provided.".into()));
        }
        arg.value.put(HamValue::Int(new))?;
        Ok(1)
    }),
    ("SetHamParamItemInfo", |s, vm, p| {
        let new = vm.param(p, 2)?;
        if new == 0 {
            return Err(AmxError::Native("Null ItemInfo handle provided.".into()));
        }
        s.ham_item(new)?;
        set_param(s, vm, p, HamValue::Int(new))
    }),
    ("CreateHamItemInfo", |s, _, _| {
        s.ham.next_item += 1;
        let handle = s.ham.next_item;
        s.ham.items.insert(handle, HamItemInfo::default());
        Ok(handle)
    }),
    ("FreeHamItemInfo", |s, vm, p| {
        Ok(i32::from(s.ham.items.remove(&vm.param(p, 1)?).is_some()))
    }),
    ("GetHamItemInfo", |s, vm, p| {
        let which = vm.param(p, 2)?;
        let item = s.ham_item(vm.param(p, 1)?)?;
        if let Some(v) = item_number(item, which) {
            return Ok(*v);
        }
        let text = item_text(item, which).ok_or_else(|| unknown_member(which))?;
        let count = vm.param_count(p)?;
        if count < 4 {
            let text = format!("Bad arg count.  Expected 4, got {count}.");
            return Err(AmxError::Native(text));
        }
        put_text(vm, vm.param(p, 3)?, text, vm.arg(p, 4)?)
    }),
    ("SetHamItemInfo", |s, vm, p| {
        let which = vm.param(p, 2)?;
        let count = vm.param_count(p)?;
        let item = s.ham_item(vm.param(p, 1)?)?;
        if count < 3 {
            let text = format!("Bad arg count.  Expected 3, got {count}.");
            return Err(AmxError::Native(text));
        }
        if let Some(v) = item_number(item, which) {
            *v = vm.arg(p, 3)?;
            return Ok(1);
        }
        let text = item_text(item, which).ok_or_else(|| unknown_member(which))?;
        *text = vm.param_string(p, 3)?;
        Ok(text.len() as i32)
    }),
];

/// What the game's own trace functions take, from the numbers a plugin sees.
impl crate::fakemeta::TraceResultData {
    fn to_trace(&self, eng: &EngineApi<'_>) -> EntTrace {
        let mut trace = cs_engine::collision::TraceResult::clear(self.end_pos);
        trace.fraction = self.fraction;
        trace.plane_normal = self.plane_normal;
        trace.all_solid = self.all_solid;
        trace.start_solid = self.start_solid;
        trace.hitgroup = self.hitgroup;
        let hit = u16::try_from(self.p_hit).ok();
        let ent = hit.and_then(|h| eng.entity_ids().into_iter().find(|id| id.index == h));
        EntTrace { trace, ent }
    }
}
