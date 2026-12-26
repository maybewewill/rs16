//! `cvars.inc`: cvars by name and by pointer, with bounds, bound variables and change hooks.
//!
//! The engine's registry owns the values. The host only remembers which cvars plugins asked for
//! and compares: after a native has set one, and once in every frame for the changes that come
//! from the console.

use std::collections::VecDeque;

use cs_engine::EngineApi;

use crate::natives::{
    AmxxHostState, AmxxNativeDispatch, format_amxx_float, parse_cvar_f32, parse_cvar_i32,
};
use crate::plugins::Arg;
use crate::runtime::AmxxPlugin;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

pub const TOO_LOW: &str = "The minimum value can not be above the maximum value";
pub const TOO_HIGH: &str = "The maximum value can not be below the minimum value";

const LOWER: usize = 0;
const UPPER: usize = 1;

/// A cvar a plugin has a pointer to: its place in the list plus one.
#[derive(Debug, Clone)]
pub(crate) struct AmxxCvar {
    pub(crate) name: String,
    /// The plugin that registered it on this map.
    owner: Option<usize>,
    /// No cvar of the engine or the game: a plugin brought it.
    ours: bool,
    default: String,
    description: String,
    /// A plugin of this map set limits: they go with it.
    bounded: bool,
    /// The value the hooks and the bound variables know.
    seen: String,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Num,
    Float,
    Text(usize),
}

#[derive(Debug, Clone)]
struct Bind {
    cvar: usize,
    plugin: usize,
    addr: i32,
    kind: Kind,
}

#[derive(Debug, Clone)]
struct Hook {
    cvar: usize,
    plugin: usize,
    callback: String,
    enabled: bool,
}

#[derive(Debug, Default)]
pub(crate) struct CvarStore {
    pub(crate) list: Vec<AmxxCvar>,
    binds: Vec<Bind>,
    hooks: Vec<Hook>,
}

impl CvarStore {
    /// The map changes: the cvars stay, what belonged to the plugins' code goes.
    pub(crate) fn forget_plugins(&mut self) {
        self.binds.clear();
        self.hooks.clear();
        for c in &mut self.list {
            c.owner = None;
        }
    }

    /// The limits that plugins set go when their code goes.
    pub(crate) fn drop_bounds(&mut self, eng: &mut EngineApi<'_>) {
        for c in self.list.iter_mut().filter(|c| c.bounded) {
            c.bounded = false;
            eng.set_cvar_bounds(&c.name, [None; 2]);
        }
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.list
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn is_hooked(&self, name: &str) -> bool {
        let i = self.find(name);
        self.hooks.iter().any(|h| Some(h.cvar) == i)
    }

    /// The place of a cvar that exists, listed from now on.
    fn index(&mut self, eng: &EngineApi<'_>, name: &str) -> Option<usize> {
        if let Some(i) = self.find(name) {
            return Some(i);
        }
        let value = eng.cvar_str(name)?;
        self.list.push(AmxxCvar {
            name: name.to_string(),
            owner: None,
            ours: false,
            default: value.clone(),
            description: String::new(),
            bounded: false,
            seen: value,
        });
        Some(self.list.len() - 1)
    }
}

fn fail<T>(text: impl Into<String>) -> Result<T, AmxError> {
    Err(AmxError::Native(text.into()))
}

/// Changes the `FCVAR_*` flags of a cvar; `false` for one that is missing or whose flags no
/// plugin may touch. `FCVAR_PROTECTED` stays: it keeps passwords from being read.
pub fn change_cvar_flags(
    eng: &mut EngineApi<'_>,
    name: &str,
    change: impl FnOnce(i32) -> i32,
) -> bool {
    const LOCKED: [&str; 4] = ["amx_version", "amxmodx_version", "fun_version", "sv_cheats"];
    const PROTECTED: i32 = 1 << 5;
    let locked = LOCKED.iter().any(|l| l.eq_ignore_ascii_case(name));
    match eng.cvar_flags(name) {
        Some(flags) if !locked => {
            eng.set_cvar_flags(name, change(flags) | (flags & PROTECTED));
            true
        }
        _ => false,
    }
}

fn write_bind(vm: &mut PawnVm, bind: &Bind, value: &str) -> Result<(), AmxError> {
    match bind.kind {
        Kind::Num => vm.write_cell(bind.addr, parse_cvar_i32(value)),
        Kind::Float => vm.write_cell(bind.addr, parse_cvar_f32(value).to_bits() as i32),
        Kind::Text(max) => vm.set_bytes(bind.addr, value.as_bytes(), max).map(drop),
    }
}

impl AmxxHostState {
    pub fn cvar_str(&self, eng: &EngineApi<'_>, name: &str) -> Option<String> {
        eng.cvar_str(name)
    }

    /// The names of the cvars this plugin registered.
    pub fn cvars_of(&self, plugin: usize) -> impl Iterator<Item = &str> {
        let of = move |c: &&AmxxCvar| c.owner == Some(plugin);
        self.plugin_cvars().filter(of).map(|c| c.name.as_str())
    }

    /// Names of the cvars plugins registered.
    pub(crate) fn plugin_cvars(&self) -> impl Iterator<Item = &AmxxCvar> {
        self.cvars.list.iter().filter(|c| c.owner.is_some())
    }
}

impl AmxxCvar {
    pub(crate) fn owner(&self) -> Option<usize> {
        self.owner
    }

    /// Its entry in a file of `AutoExecConfig`.
    pub(crate) fn config_lines(&self, eng: &EngineApi<'_>) -> String {
        let mut out: String = self
            .description
            .lines()
            .map(|l| format!("// {l}\n"))
            .collect();
        out += &format!("// -\n// Default: \"{}\"\n", self.default);
        let bounds = eng.cvar_bounds(&self.name);
        for (what, bound) in ["Minimum", "Maximum"].iter().zip(bounds) {
            if let Some(b) = bound {
                out += &format!("// {what}: \"{b:.6}\"\n");
            }
        }
        let value = eng.cvar_str(&self.name).unwrap_or_default();
        out + &format!("{} \"{value}\"\n\n", self.name)
    }
}

impl AmxxNativeDispatch<'_, '_> {
    /// The cvar of a pointer.
    fn pcvar(&self, vm: &PawnVm, p: i32) -> Result<usize, AmxError> {
        let i = usize::try_from(vm.param(p, 1)?.wrapping_sub(1)).ok();
        i.filter(|&i| i < self.state.cvars.list.len())
            .map_or_else(|| fail("Invalid CVAR pointer"), Ok)
    }

    fn pcvar_value(&self, vm: &PawnVm, p: i32) -> Result<String, AmxError> {
        let name = &self.state.cvars.list[self.pcvar(vm, p)?].name;
        Ok(self.eng.cvar_str(name).unwrap_or_default())
    }

    fn named_value(&self, vm: &PawnVm, p: i32) -> Result<String, AmxError> {
        let name = vm.param_string(p, 1)?;
        Ok(self.eng.cvar_str(&name).unwrap_or_default())
    }

    fn set_value(&mut self, vm: &mut PawnVm, name: &str, value: &str) -> Res {
        self.eng.set_cvar(name, value);
        self.sync_cvars(vm);
        Ok(1)
    }

    fn set_pcvar(&mut self, vm: &mut PawnVm, p: i32, value: &str) -> Res {
        let name = self.state.cvars.list[self.pcvar(vm, p)?].name.clone();
        self.set_value(vm, &name, value)
    }

    fn set_named(&mut self, vm: &mut PawnVm, p: i32, value: &str) -> Res {
        let name = vm.param_string(p, 1)?;
        self.set_value(vm, &name, value)
    }

    /// `server_exec`: sets the cvars at the head of the queue of `server_cmd` now. Behind the
    /// first other command the order has to stay, so the rest runs with the next frame.
    pub(crate) fn exec_cvars(&mut self, vm: &mut PawnVm) {
        let texts = std::mem::take(&mut self.state.pending_server_cmds);
        let commands = texts
            .iter()
            .flat_map(|t| cs_engine::cfgexec::split_cfg_commands(t));
        let mut commands: VecDeque<String> = commands.collect();
        while let Some((name, value)) = commands.front().and_then(|c| c.trim().split_once(' '))
            && self.eng.cvar_str(name).is_some()
        {
            let value = value.trim().trim_matches('"').to_string();
            let name = name.to_string();
            commands.pop_front();
            self.eng.set_cvar(&name, &value);
        }
        self.state.pending_server_cmds = commands.into();
        self.sync_cvars(vm);
    }

    /// Finds the cvars that changed: holds them inside their bounds, updates the bound variables
    /// and calls the hooks.
    pub(crate) fn sync_cvars(&mut self, vm: &mut PawnVm) {
        for i in 0..self.state.cvars.list.len() {
            let c = &self.state.cvars.list[i];
            // The registry holds the value inside the limits.
            let Some(value) = self.eng.cvar_str(&c.name) else {
                continue;
            };
            if value == c.seen {
                continue;
            }
            let old = std::mem::replace(&mut self.state.cvars.list[i].seen, value.clone());
            for bind in self.state.cvars.binds.iter().filter(|b| b.cvar == i) {
                let running = self.state.calls.running.last() == Some(&bind.plugin);
                let there = match self.peers.get_mut(bind.plugin) {
                    _ if running => &mut *vm,
                    Some(AmxxPlugin { vm, .. }) => vm,
                    None => continue,
                };
                // The address was good when the variable was bound.
                let _ = write_bind(there, bind, &value);
            }
            let hooks = self.state.cvars.hooks.iter();
            let hooks: Vec<_> = hooks
                .filter(|h| h.cvar == i && h.enabled)
                .cloned()
                .collect();
            for h in hooks {
                let mut args = [
                    Arg::Cell(i as i32 + 1),
                    Arg::text(old.as_bytes(), None),
                    Arg::text(value.as_bytes(), None),
                ];
                self.call_public(vm, h.plugin, &h.callback, &mut args);
            }
        }
    }

    fn register(&mut self, vm: &PawnVm, p: i32) -> Result<usize, AmxError> {
        let (name, value) = (vm.param_string(p, 1)?, vm.param_string(p, 2)?);
        let made = self.eng.register_cvar(&name, &value, vm.param_or(p, 3, 0)?);
        let Some(i) = self.state.cvars.index(self.eng, &name) else {
            return fail(format!("Could not register cvar \"{name}\""));
        };
        let c = &mut self.state.cvars.list[i];
        c.ours |= made;
        if c.ours && c.owner.is_none() {
            c.owner = Some(self.plugin_idx);
            c.default = value;
        }
        Ok(i)
    }

    fn bind(&mut self, vm: &mut PawnVm, p: i32, kind: Kind) -> Res {
        let cvar = self.pcvar(vm, p)?;
        let addr = vm.param(p, 2)?;
        if !vm.is_global(addr) {
            return fail("Cvars can only be bound to global variables");
        }
        let plugin = self.plugin_idx;
        let binds = &self.state.cvars.binds;
        if binds
            .iter()
            .any(|b| b.plugin == plugin && b.addr == addr && b.cvar != cvar)
        {
            return fail("A global variable can not be bound to multiple Cvars");
        }
        let bind = Bind {
            cvar,
            plugin,
            addr,
            kind,
        };
        let value = self.pcvar_value(vm, p)?;
        write_bind(vm, &bind, &value)?;
        self.state.cvars.binds.push(bind);
        Ok(1)
    }

    fn change_flags(&mut self, name: &str, change: impl FnOnce(i32) -> i32) -> i32 {
        i32::from(change_cvar_flags(self.eng, name, change))
    }

    /// Sets the limits of a cvar of the list, and tells of the value they changed.
    fn limit(&mut self, vm: &mut PawnVm, i: usize, bounds: [Option<f32>; 2]) {
        let c = &mut self.state.cvars.list[i];
        c.bounded = bounds != [None; 2];
        self.eng.set_cvar_bounds(&c.name, bounds);
        self.sync_cvars(vm);
    }
}

fn put(vm: &mut PawnVm, p: i32, out: usize, s: &str) -> Res {
    let max = vm.param(p, out + 1)?.max(0) as usize;
    let addr = vm.param(p, out)?;
    Ok(vm.set_bytes(addr, s.as_bytes(), max)? as i32)
}

fn switch_hook(d: &mut AmxxNativeDispatch<'_, '_>, vm: &PawnVm, p: i32, on: bool) -> Res {
    let i = usize::try_from(vm.param(p, 1)?.wrapping_sub(1)).unwrap_or(usize::MAX);
    match d.state.cvars.hooks.get_mut(i) {
        Some(h) => {
            h.enabled = on;
            Ok(1)
        }
        None => fail("Invalid cvar hook handle"),
    }
}

/// `CvarBounds:type`.
fn bound(vm: &PawnVm, p: i32) -> Result<usize, AmxError> {
    match vm.param(p, 2)? {
        0 => Ok(UPPER),
        1 => Ok(LOWER),
        n => fail(format!("Invalid CvarBounds value: {n}")),
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    (
        "register_cvar",
        |d, vm, p| Ok(d.register(vm, p)? as i32 + 1),
    ),
    ("create_cvar", |d, vm, p| {
        let low = (vm.param_or(p, 5, 0)? != 0).then_some(vm.param_f32(p, 6)?);
        let high = (vm.param_or(p, 7, 0)? != 0).then_some(vm.param_f32(p, 8)?);
        if let (Some(low), Some(high)) = (low, high)
            && low > high
        {
            return fail(TOO_LOW);
        }
        let i = d.register(vm, p)?;
        let description = vm.param_string(p, 4)?;
        let c = &mut d.state.cvars.list[i];
        d.eng.set_cvar_help(&c.name, &description);
        c.description = description;
        d.limit(vm, i, [low, high]);
        Ok(i as i32 + 1)
    }),
    ("cvar_exists", |d, vm, p| {
        Ok(i32::from(d.eng.cvar_str(&vm.param_string(p, 1)?).is_some()))
    }),
    ("get_cvar_pointer", |d, vm, p| {
        let i = d.state.cvars.index(d.eng, &vm.param_string(p, 1)?);
        Ok(i.map_or(0, |i| i as i32 + 1))
    }),
    ("get_cvar_num", |d, vm, p| {
        Ok(parse_cvar_i32(&d.named_value(vm, p)?))
    }),
    ("get_cvar_float", |d, vm, p| {
        Ok(parse_cvar_f32(&d.named_value(vm, p)?).to_bits() as i32)
    }),
    ("get_cvar_string", |d, vm, p| {
        let value = d.named_value(vm, p)?;
        put(vm, p, 2, &value)
    }),
    ("set_cvar_num", |d, vm, p| {
        let value = vm.param(p, 2)?.to_string();
        d.set_named(vm, p, &value)
    }),
    ("set_cvar_float", |d, vm, p| {
        let value = format_amxx_float(vm.param_f32(p, 2)?);
        d.set_named(vm, p, &value)
    }),
    ("set_cvar_string", |d, vm, p| {
        let value = vm.param_string(p, 2)?;
        d.set_named(vm, p, &value)
    }),
    ("get_pcvar_num", |d, vm, p| {
        Ok(parse_cvar_i32(&d.pcvar_value(vm, p)?))
    }),
    ("get_pcvar_bool", |d, vm, p| {
        Ok(i32::from(parse_cvar_i32(&d.pcvar_value(vm, p)?) != 0))
    }),
    ("get_pcvar_float", |d, vm, p| {
        Ok(parse_cvar_f32(&d.pcvar_value(vm, p)?).to_bits() as i32)
    }),
    ("get_pcvar_string", |d, vm, p| {
        let value = d.pcvar_value(vm, p)?;
        put(vm, p, 2, &value)
    }),
    ("set_pcvar_bool", |d, vm, p| {
        let value = i32::from(vm.param(p, 2)? != 0).to_string();
        d.set_pcvar(vm, p, &value)
    }),
    ("set_pcvar_num", |d, vm, p| {
        let value = vm.param(p, 2)?.to_string();
        d.set_pcvar(vm, p, &value)
    }),
    ("set_pcvar_float", |d, vm, p| {
        let value = format_amxx_float(vm.param_f32(p, 2)?);
        d.set_pcvar(vm, p, &value)
    }),
    ("set_pcvar_string", |d, vm, p| {
        let value = vm.param_string(p, 2)?;
        d.set_pcvar(vm, p, &value)
    }),
    // Flags.
    ("get_cvar_flags", |d, vm, p| {
        Ok(d.eng.cvar_flags(&vm.param_string(p, 1)?).unwrap_or(0))
    }),
    ("set_cvar_flags", |d, vm, p| {
        let (name, flags) = (vm.param_string(p, 1)?, vm.param(p, 2)?);
        Ok(d.change_flags(&name, |old| old | flags))
    }),
    ("remove_cvar_flags", |d, vm, p| {
        let (name, flags) = (vm.param_string(p, 1)?, vm.param_or(p, 2, -1)?);
        Ok(d.change_flags(&name, |old| old & !flags))
    }),
    ("get_pcvar_flags", |d, vm, p| {
        let i = d.pcvar(vm, p)?;
        Ok(d.eng.cvar_flags(&d.state.cvars.list[i].name).unwrap_or(0))
    }),
    ("set_pcvar_flags", |d, vm, p| {
        let (i, flags) = (d.pcvar(vm, p)?, vm.param(p, 2)?);
        let name = d.state.cvars.list[i].name.clone();
        Ok(d.change_flags(&name, |_| flags))
    }),
    // Bounds.
    ("get_pcvar_bounds", |d, vm, p| {
        let name = &d.state.cvars.list[d.pcvar(vm, p)?].name;
        let bound = d.eng.cvar_bounds(name)[bound(vm, p)?];
        if let Some(b) = bound {
            vm.write_cell(vm.param(p, 3)?, b.to_bits() as i32)?;
        }
        Ok(i32::from(bound.is_some()))
    }),
    ("set_pcvar_bounds", |d, vm, p| {
        let (i, which) = (d.pcvar(vm, p)?, bound(vm, p)?);
        let value = (vm.param(p, 3)? != 0).then_some(vm.param_f32(p, 4)?);
        let mut bounds = d.eng.cvar_bounds(&d.state.cvars.list[i].name);
        if let (Some(new), Some(other)) = (value, bounds[1 - which])
            && (if which == LOWER {
                new > other
            } else {
                new < other
            })
        {
            return fail(if which == LOWER { TOO_LOW } else { TOO_HIGH });
        }
        bounds[which] = value;
        d.limit(vm, i, bounds);
        Ok(1)
    }),
    // Variables and hooks.
    ("bind_pcvar_num", |d, vm, p| d.bind(vm, p, Kind::Num)),
    ("bind_pcvar_float", |d, vm, p| d.bind(vm, p, Kind::Float)),
    ("bind_pcvar_string", |d, vm, p| {
        let max = vm.param(p, 3)?.max(0) as usize;
        d.bind(vm, p, Kind::Text(max))
    }),
    ("hook_cvar_change", |d, vm, p| {
        let cvar = d.pcvar(vm, p)?;
        let callback = vm.param_string(p, 2)?;
        if vm.find_public(&callback).is_none() {
            return fail(format!("Function \"{callback}\" is not present"));
        }
        d.state.cvars.hooks.push(Hook {
            cvar,
            plugin: d.plugin_idx,
            callback,
            enabled: true,
        });
        Ok(d.state.cvars.hooks.len() as i32)
    }),
    ("enable_cvar_hook", |d, vm, p| switch_hook(d, vm, p, true)),
    ("disable_cvar_hook", |d, vm, p| switch_hook(d, vm, p, false)),
    // The list of `amxx cvars`.
    ("get_plugins_cvarsnum", |d, _, _| {
        Ok(d.state.plugin_cvars().count() as i32)
    }),
    ("get_plugins_cvar", |d, vm, p| {
        let n = usize::try_from(vm.param(p, 1)?).unwrap_or(usize::MAX);
        let mine = d.state.cvars.list.iter().enumerate();
        let Some((i, c)) = mine.filter(|(_, c)| c.owner.is_some()).nth(n) else {
            return Ok(0);
        };
        put(vm, p, 2, &c.name)?;
        let flags = d.eng.cvar_flags(&c.name).unwrap_or(0);
        for (at, v) in [
            (4, flags),
            (5, c.owner.map_or(-1, |o| o as i32)),
            (6, i as i32 + 1),
        ] {
            if vm.param_count(p)? >= at {
                vm.write_cell(vm.param(p, at)?, v)?;
            }
        }
        if vm.param_count(p)? >= 8 && vm.param(p, 8)? > 0 {
            put(vm, p, 7, &c.description)?;
        }
        Ok(1)
    }),
];
