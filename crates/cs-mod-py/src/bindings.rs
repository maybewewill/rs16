//! Rich `cs16` Python runtime bindings: `mod`, `vfx`, `Player`, `Entity`, `Event`, `Menu`,
//! `CustomWeapon`, `Storage`, `Leaderboard`, constants, and decorators.

use std::collections::BTreeMap;

use cs_mod_api::services::{LangCatalog, RpcEventSubscriber, RpcExportEntry};
use cs_mod_api::{
    AdminFlags, ArmorKind, BarTimeSpec, CustomWeaponSpec, DhudMessageSpec, HookAction, HookId,
    HookPhase, HttpPostJsonSpec, HudMessageSpec, LeaderboardEntry, MenuCreateSpec, MenuDisplaySpec,
    MenuItemSpec, Permission, PlainHudSpec, RpcEmitEventSpec, RpcValue, ScreenFadeSpec,
    ScreenShakeSpec, ShowMotdSpec, StandSpot, TeamKind, VfxOp,
};
use cs_mod_host::live::{LiveValue, is_entity_field};
use cs_mod_host::natives::{
    EngineOp, EngineSnapshot, EntitySnap, PluginFile, SOUND_ATTENUATION, SOUND_PITCH, TimerRequest,
};
use cs_mod_host::webhook::{WEBHOOK_MAX_REQUEST_BYTES, is_host_allowed, parse_webhook_url};

use crate::error::PyError;
use crate::json_codec::json_dumps;
use crate::live;
use crate::runtime::load_texts;
use crate::signature::{self, Args, Table, clamp32};
use crate::value::{
    HeapObj, NativeObjKind, ObjId, PyDecoratorKind, PyEventObj, PyKey, PyMenuObj, PyPluginMeta,
    PyVal,
};
use crate::vm::{
    HostBridge, PyVm, RegisteredChatCmd, RegisteredConsoleCmd, RegisteredPyHook,
    RegisteredStartupTimer,
};

pub fn install_cs16_module(vm: &mut PyVm) -> Result<(), PyError> {
    let mod_id = vm.alloc(HeapObj::Native(NativeObjKind::Mod))?;
    let vfx_id = vm.alloc(HeapObj::Native(NativeObjKind::Vfx))?;
    let player_ctor = vm.alloc(HeapObj::NativeFn("cs16.Player".to_string()))?;
    let menu_ctor = vm.alloc(HeapObj::NativeFn("cs16.Menu".to_string()))?;
    let cwpn_ctor = vm.alloc(HeapObj::NativeFn("cs16.CustomWeapon".to_string()))?;

    let color_mod = make_namespace(
        vm,
        "Color",
        vec![
            ("DEFAULT", PyVal::Str("\x01".to_string())),
            ("NORMAL", PyVal::Str("\x01".to_string())),
            ("YELLOW", PyVal::Str("\x01".to_string())),
            ("TEAM", PyVal::Str("\x03".to_string())),
            ("GREEN", PyVal::Str("\x04".to_string())),
            ("MENU_YELLOW", PyVal::Str("\\y".to_string())),
            ("MENU_WHITE", PyVal::Str("\\w".to_string())),
            ("MENU_RED", PyVal::Str("\\r".to_string())),
            ("MENU_GREY", PyVal::Str("\\d".to_string())),
            ("MENU_RIGHT", PyVal::Str("\\R".to_string())),
        ],
    )?;

    let hook_action_mod = make_namespace(
        vm,
        "HookAction",
        vec![
            ("CONTINUE", PyVal::Int(HookAction::Continue as i64)),
            ("HANDLED", PyVal::Int(HookAction::Handled as i64)),
            ("OVERRIDE", PyVal::Int(HookAction::Override as i64)),
            ("SUPERCEDE", PyVal::Int(HookAction::Supercede as i64)),
        ],
    )?;

    let hook_phase_mod = make_namespace(
        vm,
        "HookPhase",
        vec![
            ("PRE", PyVal::Int(HookPhase::Pre as i64)),
            ("POST", PyVal::Int(HookPhase::Post as i64)),
        ],
    )?;

    let armor_mod = make_namespace(
        vm,
        "Armor",
        vec![
            ("NONE", PyVal::Int(ArmorKind::None as i64)),
            ("KEVLAR", PyVal::Int(ArmorKind::Kevlar as i64)),
            ("VESTHELM", PyVal::Int(ArmorKind::VestHelm as i64)),
        ],
    )?;

    let team_mod = make_namespace(
        vm,
        "Team",
        vec![
            ("UNASSIGNED", PyVal::Int(TeamKind::Unassigned as i64)),
            ("TERRORIST", PyVal::Int(TeamKind::Terrorist as i64)),
            ("T", PyVal::Int(TeamKind::Terrorist as i64)),
            ("CT", PyVal::Int(TeamKind::Ct as i64)),
            ("COUNTER_TERRORIST", PyVal::Int(TeamKind::Ct as i64)),
            ("SPECTATOR", PyVal::Int(TeamKind::Spectator as i64)),
            ("SPEC", PyVal::Int(TeamKind::Spectator as i64)),
        ],
    )?;

    let weapon_id_mod = make_namespace(
        vm,
        "WeaponId",
        vec![
            ("NONE", PyVal::Int(0)),
            ("P228", PyVal::Int(1)),
            ("GLOCK", PyVal::Int(2)),
            ("SCOUT", PyVal::Int(3)),
            ("HEGRENADE", PyVal::Int(4)),
            ("XM1014", PyVal::Int(5)),
            ("C4", PyVal::Int(6)),
            ("MAC10", PyVal::Int(7)),
            ("AUG", PyVal::Int(8)),
            ("SMOKEGRENADE", PyVal::Int(9)),
            ("ELITE", PyVal::Int(10)),
            ("FIVESEVEN", PyVal::Int(11)),
            ("UMP45", PyVal::Int(12)),
            ("SG550", PyVal::Int(13)),
            ("GALIL", PyVal::Int(14)),
            ("FAMAS", PyVal::Int(15)),
            ("USP", PyVal::Int(16)),
            ("GLOCK18", PyVal::Int(17)),
            ("AWP", PyVal::Int(18)),
            ("MP5N", PyVal::Int(19)),
            ("MP5NAVY", PyVal::Int(19)),
            ("M249", PyVal::Int(20)),
            ("M3", PyVal::Int(21)),
            ("M4A1", PyVal::Int(22)),
            ("TMP", PyVal::Int(23)),
            ("G3SG1", PyVal::Int(24)),
            ("FLASHBANG", PyVal::Int(25)),
            ("DEAGLE", PyVal::Int(26)),
            ("SG552", PyVal::Int(27)),
            ("AK47", PyVal::Int(28)),
            ("KNIFE", PyVal::Int(29)),
            ("P90", PyVal::Int(30)),
            ("SHIELD", PyVal::Int(SHIELD)),
            ("SHIELDGUN", PyVal::Int(SHIELD)),
        ],
    )?;

    let button_mod = make_namespace(
        vm,
        "Button",
        vec![
            ("ATTACK", PyVal::Int(1 << 0)),
            ("JUMP", PyVal::Int(1 << 1)),
            ("DUCK", PyVal::Int(1 << 2)),
            ("FORWARD", PyVal::Int(1 << 3)),
            ("BACK", PyVal::Int(1 << 4)),
            ("USE", PyVal::Int(1 << 5)),
            ("CANCEL", PyVal::Int(1 << 6)),
            ("LEFT", PyVal::Int(1 << 7)),
            ("RIGHT", PyVal::Int(1 << 8)),
            ("MOVELEFT", PyVal::Int(1 << 9)),
            ("MOVERIGHT", PyVal::Int(1 << 10)),
            ("ATTACK2", PyVal::Int(1 << 11)),
            ("RUN", PyVal::Int(1 << 12)),
            ("RELOAD", PyVal::Int(1 << 13)),
        ],
    )?;

    let render_fx_mod = make_namespace(
        vm,
        "RenderFx",
        vec![
            ("NONE", PyVal::Int(0)),
            ("PULSE_SLOW", PyVal::Int(1)),
            ("PULSE_FAST", PyVal::Int(2)),
            ("HOLOGRAM", PyVal::Int(16)),
            ("GLOW_SHELL", PyVal::Int(19)),
        ],
    )?;

    let render_mode_mod = make_namespace(
        vm,
        "RenderMode",
        vec![
            ("NORMAL", PyVal::Int(0)),
            ("TRANS_COLOR", PyVal::Int(1)),
            ("TRANS_TEXTURE", PyVal::Int(2)),
            ("GLOW", PyVal::Int(3)),
            ("TRANS_ALPHA", PyVal::Int(4)),
            ("TRANS_ADD", PyVal::Int(5)),
        ],
    )?;

    let hook_ids: Vec<(String, PyVal)> = HookId::ALL
        .iter()
        .map(|h| (h.as_name().to_ascii_uppercase(), PyVal::Int(*h as i64)))
        .collect();
    let hook_ids = hook_ids.iter().map(|(n, v)| (n.as_str(), v.clone()));
    let hook_id_mod = make_namespace(vm, "HookId", hook_ids.collect())?;

    let mut cs16_attrs = BTreeMap::new();
    cs16_attrs.insert("mod".to_string(), PyVal::Handle(mod_id));
    cs16_attrs.insert("vfx".to_string(), PyVal::Handle(vfx_id));
    cs16_attrs.insert("Player".to_string(), PyVal::Handle(player_ctor));
    cs16_attrs.insert("Menu".to_string(), PyVal::Handle(menu_ctor));
    cs16_attrs.insert("CustomWeapon".to_string(), PyVal::Handle(cwpn_ctor));
    let custom = vm.alloc(HeapObj::NativeFn("cs16.weapon_custom".to_string()))?;
    let weapon = vm.alloc(HeapObj::Native(NativeObjKind::Module {
        name: "Weapon".to_string(),
        attrs: BTreeMap::from([("custom".to_string(), PyVal::Handle(custom))]),
    }))?;
    cs16_attrs.insert("Weapon".to_string(), PyVal::Handle(weapon));
    cs16_attrs.insert("Color".to_string(), color_mod);
    cs16_attrs.insert("HookAction".to_string(), hook_action_mod);
    cs16_attrs.insert("HookPhase".to_string(), hook_phase_mod);
    cs16_attrs.insert("HookId".to_string(), hook_id_mod);
    cs16_attrs.insert("Armor".to_string(), armor_mod);
    cs16_attrs.insert("Team".to_string(), team_mod);
    cs16_attrs.insert("WeaponId".to_string(), weapon_id_mod);
    cs16_attrs.insert("Button".to_string(), button_mod);
    cs16_attrs.insert("RenderFx".to_string(), render_fx_mod);
    cs16_attrs.insert("RenderMode".to_string(), render_mode_mod);

    for class in live::classes().chain(TYPES.iter().copied()) {
        let make = vm.alloc(HeapObj::NativeFn(format!("cs16.new.{class}")))?;
        cs16_attrs.insert(class.to_string(), PyVal::Handle(make));
    }

    let cs16_id = vm.alloc(HeapObj::Native(NativeObjKind::Module {
        name: "cs16".to_string(),
        attrs: cs16_attrs,
    }))?;
    vm.modules
        .insert("cs16".to_string(), PyVal::Handle(cs16_id));
    Ok(())
}

/// Names of the stub that a plugin imports only to write them as types: `def show(cvar: Cvar)`. The
/// objects come from functions, so nobody can make one.
const TYPES: &[&str] = &[
    "ArmouryInfo",
    "BoxWeapon",
    "CallTime",
    "Cvar",
    "Entity",
    "Event",
    "Fields",
    "HostageInfo",
    "Hud",
    "ItemInfo",
    "Leaderboard",
    "Mod",
    "Moment",
    "OpenMenu",
    "Place",
    "Plugin",
    "PluginInfo",
    "Rgb",
    "Rgba",
    "Round",
    "Stats",
    "Storage",
    "Task",
    "Test",
    "Trace",
    "Vault",
    "Vec3",
    "Vfx",
];

fn make_namespace(
    vm: &mut PyVm,
    name: &str,
    entries: Vec<(&str, PyVal)>,
) -> Result<PyVal, PyError> {
    let mut attrs = BTreeMap::new();
    for (k, v) in entries {
        attrs.insert(k.to_string(), v);
    }
    let id = vm.alloc(HeapObj::Native(NativeObjKind::Module {
        name: name.to_string(),
        attrs,
    }))?;
    Ok(PyVal::Handle(id))
}

pub fn call_cs16_fn(
    vm: &mut PyVm,
    name: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    if let Some(class) = name.strip_prefix("new.") {
        return live::make(vm, class, args, kwargs, host);
    }
    match name {
        "Player" => {
            let args = signature::bind(vm, name, signature::PLAYER_NEW, args, kwargs)?;
            let slot = args.slot(vm, "slot")?;
            let id = vm.alloc(HeapObj::Native(NativeObjKind::Player(slot)))?;
            Ok(PyVal::Handle(id))
        }
        "Menu" => {
            let args = signature::bind(vm, name, signature::MENU_NEW, args, kwargs)?;
            make_menu_obj(vm, args)
        }
        "CustomWeapon" => make_custom_weapon_obj(vm, args, kwargs),
        // `Weapon.custom(...)`: made and registered at once; the object takes the functions.
        "weapon_custom" => {
            let made = make_custom_weapon_obj(vm, args, kwargs)?;
            let spec = spec_of(vm, &made)
                .ok_or_else(|| vm.runtime_err("TypeError", "invalid CustomWeapon spec"))?;
            register_weapon(vm, spec, host)?;
            Ok(made)
        }
        _ => Err(vm.runtime_err("RuntimeError", format!("unknown cs16 callable '{name}'"))),
    }
}

/// How many items a page of a menu can have.
const MENU_PER_PAGE: i64 = 7;

/// One of the `items=` of a menu: a text, or `(text, info)`, or `(text, info, enabled)`.
fn menu_item(vm: &PyVm, item: &PyVal) -> Result<MenuItemSpec, PyError> {
    let wrong = || {
        let wanted = "a text, (text, info) or (text, info, enabled)";
        signature::not(vm, "Menu(): an item", wanted, item)
    };
    let parts = match item {
        PyVal::Str(label) => {
            return Ok(MenuItemSpec::selectable(label.clone(), label.clone(), true));
        }
        PyVal::Tuple(parts) => parts.to_vec(),
        other => vm.all_of(other).map_err(|_| wrong())?,
    };
    let (label, info, enabled) = match parts.as_slice() {
        [label, info] => (label, info, true),
        [label, info, enabled] => (label, info, vm.is_truthy(enabled)),
        _ => return Err(wrong()),
    };
    let (label, info) = (vm.val_to_str(label), vm.val_to_str(info));
    Ok(MenuItemSpec::selectable(label, info, enabled))
}

fn make_menu_obj(vm: &mut PyVm, args: Args<'_>) -> Result<PyVal, PyError> {
    let label = |name: &str| args.get(name).map(|v| vm.val_to_str(v));
    let items = args.get("items").map(|items| vm.all_of(items));
    let items = items.transpose()?.unwrap_or_default();
    let items = items.iter().map(|item| menu_item(vm, item));
    let menu = PyMenuObj {
        title: args.text(vm, "title")?,
        items: items.collect::<Result<_, _>>()?,
        callback: args.function(vm, "callback")?,
        per_page: args
            .int_or(vm, "per_page", MENU_PER_PAGE)?
            .clamp(0, MENU_PER_PAGE) as u8,
        allow_exit: args.flag(vm, "allow_exit", true),
        back_label: label("back_label"),
        next_label: label("next_label"),
        exit_label: label("exit_label"),
        number_color: args.text_or(vm, "number_color", "\\r"),
        created_id: None,
        shown: Vec::new(),
    };
    let id = vm.alloc(HeapObj::Native(NativeObjKind::Menu(Box::new(menu))))?;
    Ok(PyVal::Handle(id))
}

fn make_custom_weapon_obj(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
) -> Result<PyVal, PyError> {
    const OF: &str = "CustomWeapon";
    let mut spec = CustomWeaponSpec::default();
    let args = signature::bind(vm, OF, signature::CUSTOM_WEAPON_NEW, args, kwargs)?;
    for (key, value) in args.into_values() {
        let Some(value) = value.filter(|v| !matches!(v, PyVal::None)) else {
            continue;
        };
        if !spec.set(key, &vm.val_to_str(&value)) {
            let value = vm.val_to_str(&value);
            let why = format!("{OF}: `{key}` cannot be `{value}`");
            return Err(vm.runtime_err("ValueError", why));
        }
    }
    if spec.display_name.is_empty() {
        spec.display_name = spec.id_name.clone();
    }
    if let Some(why) = spec.wrong() {
        return Err(vm.runtime_err("ValueError", format!("{OF}: {why}")));
    }
    let id = vm.alloc(HeapObj::Native(NativeObjKind::CustomWeapon(Box::new(spec))))?;
    Ok(PyVal::Handle(id))
}

/// The spec behind an object of `CustomWeapon`.
fn spec_of(vm: &PyVm, value: &PyVal) -> Option<CustomWeaponSpec> {
    let PyVal::Handle(id) = value else {
        return None;
    };
    match vm.heap.get(*id) {
        Some(HeapObj::Native(NativeObjKind::CustomWeapon(spec))) => Some((**spec).clone()),
        _ => None,
    }
}

/// While a plugin loads the weapon waits for the map; later it is made at once.
fn register_weapon(
    vm: &mut PyVm,
    spec: CustomWeaponSpec,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    if may_later(vm, host.as_deref(), Permission::Entities).is_err() {
        may_later(vm, host.as_deref(), Permission::Weapons)?;
    }
    match host {
        Some(h) => h.ask(EngineOp::RegisterCustomWeapon(spec)),
        None => vm.init_custom_weapons.push(spec),
    }
    Ok(())
}

pub fn apply_decorator(
    vm: &mut PyVm,
    dec: PyDecoratorKind,
    args: Vec<PyVal>,
    mut host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let target = args
        .into_iter()
        .next()
        .ok_or_else(|| vm.runtime_err("TypeError", "decorator expects a function"))?;
    match dec {
        PyDecoratorKind::Live {
            method,
            args,
            func_at,
        } => live::decorate(vm, method, args, func_at, target, host),
        PyDecoratorKind::Info(patch) => {
            merge_meta(&mut vm.meta, patch);
            Ok(target)
        }
        PyDecoratorKind::Hook {
            hook,
            phase,
            priority,
            only,
        } => {
            // So that the server does not call for what no hook here is for.
            if let Some((call, args)) = only_call(hook) {
                let names = only.iter().map(|name| name.as_str().into());
                let all = only.is_empty().then_some(LiveValue::None);
                for name in names.chain(all) {
                    let args = args.iter().cloned().chain([name]).collect();
                    let name = call.to_string();
                    vm.init_ops.push(EngineOp::Live { name, args });
                }
            }
            vm.hooks.push(RegisteredPyHook {
                hook,
                phase,
                priority,
                only,
                func: target.clone(),
            });
            Ok(target)
        }
        PyDecoratorKind::ChatCommand {
            commands,
            suppress,
            description,
            flags,
        } => {
            vm.chat_commands.push(RegisteredChatCmd {
                commands,
                suppress,
                description,
                flags,
                func: target.clone(),
            });
            Ok(target)
        }
        PyDecoratorKind::ConsoleCommand {
            commands,
            description,
            flags,
        } => {
            vm.console_commands.push(RegisteredConsoleCmd {
                commands,
                description,
                flags,
                func: target.clone(),
            });
            Ok(target)
        }
        PyDecoratorKind::Timer {
            interval_sec,
            repeat,
            arg,
        } => {
            let local_id = vm.alloc_timer_id();
            let cb_id = vm.next_callback_id();
            let delay_ms = (interval_sec.max(0.001) * 1000.0).round() as u32;
            vm.timer_callbacks.insert(cb_id, target.clone());
            vm.timer_id_to_cb.insert(local_id, cb_id);
            vm.startup_timers.push(RegisteredStartupTimer {
                local_id,
                delay_ms,
                repeat,
                cb_id,
                arg,
            });
            Ok(target)
        }
        PyDecoratorKind::ExportFn { name } => {
            let cb_id = vm.next_callback_id();
            vm.rpc_exports.insert(cb_id, (name.clone(), target.clone()));
            if let Some(h) = host.as_deref_mut()
                && h.has_perm(Permission::Rpc)
            {
                let mut svc = h.services.lock();
                svc.rpc.export_fn(RpcExportEntry {
                    fn_name: name.clone(),
                    owner_id: h.mod_id.clone(),
                    runtime: h.runtime_kind,
                    owner_index: 0,
                    callback_id: cb_id,
                    callback_name: name,
                });
            }
            Ok(target)
        }
        PyDecoratorKind::OnEvent { event_name } => {
            let cb_id = vm.next_callback_id();
            vm.event_callbacks
                .insert(cb_id, (event_name.clone(), target.clone()));
            if let Some(h) = host
                && h.has_perm(Permission::Rpc)
            {
                let mut svc = h.services.lock();
                svc.rpc.subscribe_event(
                    event_name.clone(),
                    RpcEventSubscriber {
                        owner_id: h.mod_id.clone(),
                        runtime: h.runtime_kind,
                        owner_index: 0,
                        callback_id: cb_id,
                        callback_name: event_name,
                    },
                );
            }
            Ok(target)
        }
    }
}

fn merge_meta(dst: &mut PyPluginMeta, patch: PyPluginMeta) {
    if patch.id.is_some() {
        dst.id = patch.id;
    }
    if patch.name.is_some() {
        dst.name = patch.name;
    }
    if patch.version.is_some() {
        dst.version = patch.version;
    }
    if patch.author.is_some() {
        dst.author = patch.author;
    }
    if patch.description.is_some() {
        dst.description = patch.description;
    }
    if patch.permissions.is_some() {
        dst.permissions = patch.permissions;
    }
    if patch.fuel_per_frame.is_some() {
        dst.fuel_per_frame = patch.fuel_per_frame;
    }
}

/// The method `attr` of a native object, if there is one. Every other name is an `AttributeError`
/// where it is read: a method object is true, so `if not player.is_bto:` would never run and never
/// say why.
fn native_method(
    vm: &mut PyVm,
    obj_id: ObjId,
    kind: &str,
    known: Table,
    attr: &str,
) -> Result<PyVal, PyError> {
    if signature::params_in(known, attr).is_none() && !live::is_method(kind, attr) {
        return Err(vm.runtime_err(
            "AttributeError",
            format!("'{kind}' has no attribute '{attr}'"),
        ));
    }
    let id = vm.alloc(HeapObj::BoundNativeMethod {
        receiver: PyVal::Handle(obj_id),
        method: format!("{kind}.{attr}"),
    })?;
    Ok(PyVal::Handle(id))
}

pub fn get_native_attr(
    vm: &mut PyVm,
    obj_id: ObjId,
    native: NativeObjKind,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    match native {
        NativeObjKind::Module { attrs, name } => attrs.get(attr).cloned().ok_or_else(|| {
            vm.runtime_err(
                "AttributeError",
                format!("module '{name}' has no attribute '{attr}'"),
            )
        }),
        kind @ (NativeObjKind::Pattern(_) | NativeObjKind::Match(_)) => {
            crate::regexp::get_attr(vm, obj_id, &kind, attr)
        }
        NativeObjKind::Round => live::round::get_attr(vm, attr, host),
        NativeObjKind::Mod => match attr {
            "time_left" | "objectives" => live::round::mod_attr(vm, attr, host),
            "round" => {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Round))?;
                Ok(PyVal::Handle(id))
            }
            "vfx" => {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Vfx))?;
                Ok(PyVal::Handle(id))
            }
            "storage" => {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Storage))?;
                Ok(PyVal::Handle(id))
            }
            "leaderboard" => {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Leaderboard))?;
                Ok(PyVal::Handle(id))
            }
            "id" => Ok(PyVal::Str(vm.mod_id.clone())),
            "time" => Ok(PyVal::Float(
                host.as_deref().map_or(0.0, |h| h.snapshot.time_secs),
            )),
            "frametime" => Ok(PyVal::Float(
                host.as_deref()
                    .map_or(0.01, |h| f64::from(h.snapshot.frametime)),
            )),
            "max_clients" => Ok(PyVal::Int(
                host.as_deref()
                    .map_or(32, |h| i64::from(h.snapshot.max_clients)),
            )),
            "map_name" => Ok(PyVal::Str(
                host.as_deref()
                    .map(|h| h.snapshot.map_name.clone())
                    .unwrap_or_default(),
            )),
            _ => native_method(vm, obj_id, "mod", signature::MOD, attr),
        },
        NativeObjKind::Made { class, key } => {
            if !live::has_method(class, attr) {
                return live::get_attr(vm, (class, key), attr, host);
            }
            let id = vm.alloc(HeapObj::BoundNativeMethod {
                receiver: PyVal::Handle(obj_id),
                method: format!("made.{attr}"),
            })?;
            Ok(PyVal::Handle(id))
        }
        NativeObjKind::Vfx => native_method(vm, obj_id, "vfx", signature::VFX, attr),
        NativeObjKind::Storage => native_method(vm, obj_id, "storage", signature::STORAGE, attr),
        NativeObjKind::Leaderboard => {
            native_method(vm, obj_id, "leaderboard", signature::LEADERBOARD, attr)
        }
        NativeObjKind::Player(slot) => player_field(vm, obj_id, slot, attr, host),
        NativeObjKind::Entity(handle) => get_entity_attr(vm, obj_id, handle, attr, host),
        NativeObjKind::Weapon { slot, id } => live::weapons::get_attr(vm, slot, id, attr, host),
        NativeObjKind::Cvar { name, fallback } => {
            live::cvars::get_attr(vm, obj_id, &name, &fallback, attr, host)
        }
        NativeObjKind::Event(ev) => {
            if let Some(v) = ev.fields.get(attr) {
                return Ok(v.clone());
            }
            if attr == "hook" {
                return Ok(PyVal::Int(ev.hook as i64));
            }
            if attr == "phase" {
                return Ok(PyVal::Int(ev.phase as i64));
            }
            // Ergonomic delegation for single-player hooks so `def on_spawn(p): p.give_item(...)` works!
            if let Some(slot) = ev.single_player_slot {
                let p_id = vm.alloc(HeapObj::Native(NativeObjKind::Player(slot)))?;
                return player_field(vm, p_id, slot, attr, host);
            }
            Err(vm.runtime_err(
                "AttributeError",
                format!("'Event' has no attribute '{attr}'"),
            ))
        }
        NativeObjKind::Menu(m) => match attr {
            "title" => Ok(PyVal::Str(m.title)),
            "per_page" => Ok(PyVal::Int(i64::from(m.per_page))),
            "allow_exit" => Ok(PyVal::Bool(m.allow_exit)),
            "id" => Ok(m
                .created_id
                .map_or(PyVal::None, |i| PyVal::Int(i64::from(i)))),
            _ => native_method(vm, obj_id, "menu", signature::MENU, attr),
        },
        NativeObjKind::CustomWeapon(spec) => match attr {
            "on_shot" | "on_hit" => live::custom::get_attr(vm, obj_id, attr),
            "damage" => Ok(PyVal::Float(f64::from(spec.damage_mult))),
            "id_name" | "id" => Ok(PyVal::Str(spec.id_name)),
            "base_weapon" => Ok(PyVal::Int(i64::from(spec.base_weapon))),
            "display_name" => Ok(PyVal::Str(spec.display_name)),
            "damage_mult" => Ok(PyVal::Float(f64::from(spec.damage_mult))),
            "cost" => Ok(PyVal::Int(i64::from(spec.cost))),
            _ => Err(vm.runtime_err(
                "AttributeError",
                format!("'CustomWeapon' has no attribute '{attr}'"),
            )),
        },
        NativeObjKind::ExceptionObj { kind, message } => match attr {
            "kind" => Ok(PyVal::Str(kind)),
            "message" => Ok(PyVal::Str(message)),
            "args" => Ok(PyVal::tuple(vec![PyVal::Str(message)])),
            _ => Err(vm.runtime_err(
                "AttributeError",
                format!("exception has no attribute '{attr}'"),
            )),
        },
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("object has no attribute '{attr}'"),
        )),
    }
}

/// A field of a player: asked from the server, or read from the copy.
fn player_field(
    vm: &mut PyVm,
    player_id: ObjId,
    slot: u8,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let Some(a) = live::player_attr(attr) else {
        return get_player_attr(vm, player_id, slot, attr, host.as_deref());
    };
    let value = live::call(vm, host, a.get, &[LiveValue::Entity(i64::from(slot) + 1)])?;
    (a.answer)(vm, value)
}

fn get_player_attr(
    vm: &mut PyVm,
    player_id: ObjId,
    slot: u8,
    attr: &str,
    host: Option<&HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let ent_idx = u16::from(slot) + 1;
    let client = host.and_then(|h| h.snapshot.client(slot));
    let ent = host.and_then(|h| h.snapshot.entity(ent_idx));
    match attr {
        "slot" => Ok(PyVal::Int(i64::from(slot))),
        "index" | "ent_index" => Ok(PyVal::Int(i64::from(ent_idx))),
        "entity" => {
            let handle = ent.map_or(ent_idx.into(), EntitySnap::handle);
            let id = vm.alloc(HeapObj::Native(NativeObjKind::Entity(handle)))?;
            Ok(PyVal::Handle(id))
        }
        "active" => Ok(PyVal::Bool(client.is_some_and(|c| c.active))),
        "name" => Ok(PyVal::Str(
            client.map(|c| c.name.clone()).unwrap_or_default(),
        )),
        "steamid" => Ok(PyVal::Str(
            client.map(|c| c.steamid.clone()).unwrap_or_default(),
        )),
        "ip" => Ok(PyVal::Str(client.map(|c| c.ip.clone()).unwrap_or_default())),
        "ping" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.ping)))),
        "loss" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.loss)))),
        "health" => {
            let hp = client
                .map(|c| c.health)
                .filter(|&h| h > 0.0)
                .or_else(|| ent.map(|e| e.health))
                .unwrap_or(0.0);
            Ok(PyVal::Float(f64::from(hp)))
        }
        "max_health" => Ok(PyVal::Float(
            client.map_or(100.0, |c| f64::from(c.max_health.max(1.0))),
        )),
        "armor" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.armor)))),
        "armor_kind" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.armor_kind)))),
        "money" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.money)))),
        "frags" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.frags)))),
        "deaths" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.deaths)))),
        "score" => Ok(PyVal::tuple(vec![
            PyVal::Int(client.map_or(0, |c| i64::from(c.frags))),
            PyVal::Int(client.map_or(0, |c| i64::from(c.deaths))),
        ])),
        "team" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.team)))),
        "is_bot" => Ok(PyVal::Bool(client.is_some_and(|c| c.is_bot))),
        "alive" | "is_alive" => Ok(PyVal::Bool(client.is_some_and(|c| c.alive))),
        "active_weapon" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.active_weapon)))),
        "clip" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.clip)))),
        "bpammo" => Ok(PyVal::Int(client.map_or(0, |c| i64::from(c.bpammo)))),
        "has_defuser" => Ok(PyVal::Bool(client.is_some_and(|c| c.has_defuser))),
        "has_nvg" => Ok(PyVal::Bool(client.is_some_and(|c| c.has_nvg))),
        "admin_flags" => {
            let snap_bits = client.map_or(0, |c| c.admin_flags);
            let svc_bits = host.map_or(0, |h| h.services.lock().admins.player_flags(slot).bits());
            Ok(PyVal::Int(i64::from(snap_bits | svc_bits)))
        }
        "lang" => {
            let code = host
                .map(|h| h.services.lock().lang.player_lang(Some(slot)).to_string())
                .or_else(|| client.map(|c| c.lang.clone()))
                .unwrap_or_else(|| "en".to_string());
            Ok(PyVal::Str(code))
        }
        "origin" => {
            let o = ent.map_or([0.0; 3], |e| e.origin);
            Ok(PyVal::tuple(vec![
                PyVal::Float(f64::from(o[0])),
                PyVal::Float(f64::from(o[1])),
                PyVal::Float(f64::from(o[2])),
            ]))
        }
        "velocity" => {
            let v = ent.map_or([0.0; 3], |e| e.velocity);
            Ok(PyVal::tuple(vec![
                PyVal::Float(f64::from(v[0])),
                PyVal::Float(f64::from(v[1])),
                PyVal::Float(f64::from(v[2])),
            ]))
        }
        "aim_origin" => {
            let a = client.map_or([0.0; 3], |c| c.aim_origin);
            Ok(PyVal::tuple(vec![
                PyVal::Float(f64::from(a[0])),
                PyVal::Float(f64::from(a[1])),
                PyVal::Float(f64::from(a[2])),
            ]))
        }
        "flags" => Ok(PyVal::Int(ent.map_or(0, |e| i64::from(e.flags)))),
        "on_ground" => {
            let flags = ent.map_or(0, |e| e.flags);
            Ok(PyVal::Bool((flags & (1 << 9)) != 0))
        }
        // The command that is about to run; else the one that ran last, from the live table.
        "buttons"
            if let Some((_, buttons)) = host
                .and_then(|h| h.command)
                .filter(|c| c.0 == i32::from(slot)) =>
        {
            Ok(PyVal::Int(buttons.into()))
        }
        _ => native_method(vm, player_id, "player", signature::PLAYER, attr),
    }
}

/// The index of an entity from its handle.
fn index_of(handle: i64) -> u16 {
    (handle & 0xffff) as u16
}

/// The entity of a handle in the copy the plugin reads; `None` when it is gone.
fn entity_of<'h>(h: &'h HostBridge<'_>, handle: i64) -> Option<&'h EntitySnap> {
    let entity = h.snapshot.entity(index_of(handle))?;
    (handle < 0x1_0000 || entity.handle() == handle).then_some(entity)
}

fn get_entity_attr(
    vm: &mut PyVm,
    ent_id: ObjId,
    handle: i64,
    attr: &str,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let ent = host.as_deref().and_then(|h| entity_of(h, handle));
    match attr {
        "index" => Ok(PyVal::Int(index_of(handle).into())),
        "valid" => Ok(PyVal::Bool(ent.is_some())),
        "classname" => Ok(PyVal::Str(
            ent.map(|e| e.classname.clone()).unwrap_or_default(),
        )),
        "health" => Ok(PyVal::Float(ent.map_or(0.0, |e| f64::from(e.health)))),
        "flags" => Ok(PyVal::Int(ent.map_or(0, |e| i64::from(e.flags)))),
        "bounds" => Ok(host
            .as_deref()
            .and_then(|h| h.snapshot.boxes.get(&ent?.index))
            .map_or(PyVal::None, |b| {
                PyVal::tuple(vec![py_vec3(b.absmin), py_vec3(b.absmax)])
            })),
        "origin" => Ok(py_vec3(ent.map_or([0.0; 3], |e| e.origin))),
        "velocity" => Ok(py_vec3(ent.map_or([0.0; 3], |e| e.velocity))),
        _ if is_entity_field(attr) => {
            let args = [LiveValue::Entity(handle), LiveValue::Text(attr.to_string())];
            let value = live::call(vm, host, "ent_get", &args)?;
            live::from_live(vm, value)
        }
        _ => native_method(vm, ent_id, "entity", signature::ENTITY, attr),
    }
}

pub fn set_native_attr(
    vm: &mut PyVm,
    obj_id: ObjId,
    attr: &str,
    val: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    let kind_clone = match vm.heap.get(obj_id) {
        Some(HeapObj::Native(n)) => n.clone(),
        _ => return Err(vm.runtime_err("AttributeError", "not a native object")),
    };
    match kind_clone {
        NativeObjKind::Event(ev) => {
            crate::events::set_field(vm, obj_id, (ev.hook, ev.phase), attr, val)
        }
        NativeObjKind::Menu(_) => {
            let s = vm.val_to_str(&val);
            let n = val.as_int();
            let b = vm.is_truthy(&val);
            if let Some(HeapObj::Native(NativeObjKind::Menu(m))) = vm.heap.get_mut(obj_id) {
                match attr {
                    "title" => m.title = s,
                    "per_page" => {
                        if let Some(v) = n {
                            m.per_page = v.clamp(0, 7) as u8;
                        }
                    }
                    "allow_exit" => m.allow_exit = b,
                    "back_label" => m.back_label = Some(s),
                    "next_label" => m.next_label = Some(s),
                    "exit_label" => m.exit_label = Some(s),
                    "number_color" => m.number_color = s,
                    "callback" => m.callback = Some(val),
                    _ => {
                        return Err(vm.runtime_err(
                            "AttributeError",
                            format!("'Menu' has no writable attribute '{attr}'"),
                        ));
                    }
                }
            }
            Ok(())
        }
        NativeObjKind::Player(slot) => {
            match live::player_attr(attr).filter(|a| !a.set.is_empty()) {
                Some(a) => {
                    let args = [
                        LiveValue::Entity(i64::from(slot) + 1),
                        live::to_live(vm, &val)?,
                    ];
                    match live::call(vm, host, a.set, &args) {
                        Ok(_) => Ok(()),
                        Err(e) => Err(live::by_name(e, "player.", 1, &[attr])),
                    }
                }
                None => set_player_attr(vm, slot, attr, val, host),
            }
        }
        NativeObjKind::Entity(handle) => set_entity_attr(vm, handle, attr, val, host),
        NativeObjKind::Weapon { slot, id } => {
            live::weapons::set_attr(vm, slot, id, attr, &val, host)
        }
        NativeObjKind::Made { class, key } => live::set_attr(vm, (class, key), attr, &val, host),
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("cannot set attribute '{attr}' on native object"),
        )),
    }
}

fn set_player_attr(
    vm: &mut PyVm,
    slot: u8,
    attr: &str,
    val: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    let h = active(vm, host)?;
    let index = u16::from(slot) + 1;
    let float = |vm: &PyVm| signature::number(vm, attr, &val).map(|x| x as f32);
    let int = |vm: &PyVm| signature::whole32(vm, attr, &val);
    match attr {
        "health" => {
            require_perm(vm, h, Permission::Entities)?;
            let health = float(vm)?;
            h.ask(EngineOp::SetPlayerHealth { slot, health });
        }
        "max_health" => {
            require_perm(vm, h, Permission::Entities)?;
            let max_health = float(vm)?;
            h.ask(EngineOp::SetPlayerMaxHealth { slot, max_health });
        }
        "armor" => {
            require_perm(vm, h, Permission::Entities)?;
            let armor = int(vm)?.max(0);
            let kind = match armor {
                0 => ArmorKind::None,
                _ => ArmorKind::VestHelm,
            };
            h.ask(EngineOp::SetPlayerArmor { slot, armor, kind });
        }
        "money" => {
            require_perm(vm, h, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerMoney {
                slot,
                amount: int(vm)?.max(0),
                flash: true,
            });
        }
        "frags" => {
            require_perm(vm, h, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerScore {
                slot,
                frags: int(vm)?,
                deaths: h.snapshot.client(slot).map_or(0, |c| c.deaths),
            });
        }
        "deaths" => {
            require_perm(vm, h, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerScore {
                slot,
                frags: h.snapshot.client(slot).map_or(0, |c| c.frags),
                deaths: int(vm)?,
            });
        }
        "score" => {
            require_perm(vm, h, Permission::Entities)?;
            let pair = vm.to_vec(&val)?;
            let [frags, deaths] = pair.as_slice() else {
                return Err(vm.runtime_err("ValueError", "score expects (frags, deaths)"));
            };
            h.ask(EngineOp::SetPlayerScore {
                slot,
                frags: signature::whole32(vm, "score: frags", frags)?,
                deaths: signature::whole32(vm, "score: deaths", deaths)?,
            });
        }
        "team" => {
            require_perm(vm, h, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerTeam {
                slot,
                team: team_of(vm, "team", &val)?,
                model_class: None,
            });
        }
        "origin" => {
            require_perm(vm, h, Permission::Entities)?;
            let origin = signature::place(vm, attr, &val)?;
            h.ask(EngineOp::SetOrigin { index, origin });
        }
        "velocity" => {
            require_perm(vm, h, Permission::Entities)?;
            let velocity = signature::place(vm, attr, &val)?;
            h.ask(EngineOp::SetVelocity { index, velocity });
        }
        "gravity" => {
            require_perm(vm, h, Permission::Entities)?;
            let gravity = float(vm)?;
            h.ask(EngineOp::SetPlayerGravity { slot, gravity });
        }
        "maxspeed" => {
            require_perm(vm, h, Permission::Entities)?;
            let maxspeed = float(vm)?;
            h.ask(EngineOp::SetPlayerMaxspeed { slot, maxspeed });
        }
        "godmode" => {
            require_perm(vm, h, Permission::Entities)?;
            let enabled = vm.is_truthy(&val);
            h.ask(EngineOp::SetPlayerGodmode { slot, enabled });
        }
        "noclip" => {
            require_perm(vm, h, Permission::Entities)?;
            let enabled = vm.is_truthy(&val);
            h.ask(EngineOp::SetPlayerNoclip { slot, enabled });
        }
        "footsteps" => {
            require_perm(vm, h, Permission::Entities)?;
            let silent = !vm.is_truthy(&val);
            h.ask(EngineOp::SetPlayerFootsteps { slot, silent });
        }
        "has_defuser" => {
            require_perm(vm, h, Permission::Entities)?;
            let has = vm.is_truthy(&val);
            h.ask(EngineOp::SetUserDefuser { slot, has });
        }
        "has_nvg" => {
            require_perm(vm, h, Permission::Entities)?;
            let has = vm.is_truthy(&val);
            h.ask(EngineOp::SetUserNvg { slot, has });
        }
        "model" => {
            require_perm(vm, h, Permission::Entities)?;
            if matches!(val, PyVal::None) {
                h.ask(EngineOp::ResetPlayerModel { slot });
            } else {
                let model = vm.val_to_str(&val);
                ask_first(vm, h, "player_model_known", &[model.as_str().into()])?;
                h.ask(EngineOp::SetPlayerModel { slot, model });
            }
        }
        "lang" => {
            let code = vm.val_to_str(&val);
            let taken = h.services.lock().lang.set_player_lang(slot, None, &code);
            if taken.is_none() {
                let why = format!("lang is the code of a language, such as \"de\", not '{code}'");
                return Err(vm.runtime_err("ValueError", why));
            }
        }
        _ => {
            return Err(vm.runtime_err(
                "AttributeError",
                format!("'Player' has no writable attribute '{attr}'"),
            ));
        }
    }
    Ok(())
}

fn set_entity_attr(
    vm: &mut PyVm,
    handle: i64,
    attr: &str,
    val: PyVal,
    host: Option<&mut HostBridge<'_>>,
) -> Result<(), PyError> {
    let h = server(vm, host, Permission::Entities)?;
    let index = index_of(handle);
    if entity_of(h, handle).is_none() {
        return Err(vm.runtime_err(
            "ValueError",
            format!("the entity {index} is not there any more"),
        ));
    }
    match attr {
        "health" => {
            let health = signature::number(vm, attr, &val)? as f32;
            h.ask(EngineOp::SetHealth { index, health });
        }
        "origin" => {
            let origin = signature::place(vm, attr, &val)?;
            h.ask(EngineOp::SetOrigin { index, origin });
        }
        "velocity" => {
            let velocity = signature::place(vm, attr, &val)?;
            h.ask(EngineOp::SetVelocity { index, velocity });
        }
        "flags" => {
            let flags = signature::whole(vm, attr, &val)? as u32;
            h.ask(EngineOp::SetFlags { index, flags });
        }
        "angles" => {
            let angles = signature::place(vm, attr, &val)?;
            h.ask(EngineOp::SetAngles { index, angles });
        }
        _ if is_entity_field(attr) => {
            let name = LiveValue::Text(attr.to_string());
            let args = [LiveValue::Entity(handle), name, live::to_live(vm, &val)?];
            live::call(vm, Some(h), "ent_set", &args)?;
        }
        _ => {
            return Err(vm.runtime_err(
                "AttributeError",
                format!("'Entity' has no writable attribute '{attr}'"),
            ));
        }
    }
    Ok(())
}

/// What a method belongs to.
fn native_of(vm: &PyVm, receiver: &PyVal) -> Option<NativeObjKind> {
    let PyVal::Handle(id) = receiver else {
        return None;
    };
    match vm.heap.get(*id) {
        Some(HeapObj::Native(kind)) => Some(kind.clone()),
        _ => None,
    }
}

/// A method of a native object: `kind.name`. The arguments are given to the parameters here, so
/// that no function sees one that it does not have.
pub fn call_native_method(
    vm: &mut PyVm,
    receiver: PyVal,
    method: &str,
    mut args: Vec<PyVal>,
    mut kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let expected = |vm: &PyVm, what: &str| vm.runtime_err("TypeError", format!("expected {what}"));
    let (kind, m) = method.split_once('.').unwrap_or(("", method));
    match kind {
        "made" => live::run_made(vm, &receiver, m, args, kwargs, host),
        "mod" => {
            if let Some(method) = live::method(live::On::Mod, m) {
                return live::run(vm, method, None, args, kwargs, host);
            }
            if let Some((params, function)) = live::custom(m) {
                let args = signature::bind(vm, m, params, args, kwargs)?;
                return function(vm, args, host);
            }
            // Also without a `CustomWeapon` around what belongs into one.
            let is_spec = args.first().is_some_and(|spec| spec_of(vm, spec).is_some());
            if m == "register_custom_weapon" && !is_spec && !kwargs.contains_key("spec") {
                let kwargs = std::mem::take(&mut kwargs);
                args = vec![make_custom_weapon_obj(vm, args, kwargs)?];
            }
            let args = signature::bind_in(vm, signature::MOD, m, args, kwargs)?;
            call_mod_method(vm, m, args, host)
        }
        "cvar" => {
            let Some(NativeObjKind::Cvar { name, .. }) = native_of(vm, &receiver) else {
                return Err(expected(vm, "a Cvar"));
            };
            let args = signature::bind_in(vm, live::cvars::METHODS, m, args, kwargs)?;
            live::cvars::call_method(vm, name, m, args, host)
        }
        "custom" => {
            let Some(spec) = spec_of(vm, &receiver) else {
                return Err(expected(vm, "a CustomWeapon"));
            };
            let args = signature::bind_in(vm, live::custom::METHODS, m, args, kwargs)?;
            live::custom::call_method(vm, spec.id_name, m, args, host)
        }
        "re" => match (native_of(vm, &receiver), m.split_once('.')) {
            (Some(NativeObjKind::Pattern(p)), Some((_, name))) => {
                crate::regexp::call_pattern(vm, p, name, args, kwargs, host)
            }
            (Some(NativeObjKind::Match(found)), Some((_, name))) => {
                crate::regexp::call_match(vm, found, name, args, kwargs)
            }
            _ => Err(expected(vm, "a pattern or a match")),
        },
        "vfx" => {
            let args = signature::bind_in(vm, signature::VFX, m, args, kwargs)?;
            call_vfx_method(vm, m, args, host)
        }
        "storage" => {
            let args = signature::bind_in(vm, signature::STORAGE, m, args, kwargs)?;
            call_storage_method(vm, m, args, host)
        }
        "leaderboard" => {
            let args = signature::bind_in(vm, signature::LEADERBOARD, m, args, kwargs)?;
            call_leaderboard_method(vm, m, args, host)
        }
        "player" => {
            let Some(NativeObjKind::Player(slot)) = native_of(vm, &receiver) else {
                return Err(expected(vm, "a Player"));
            };
            if let Some(method) = live::method(live::On::Player, m) {
                let player = LiveValue::Entity(i64::from(slot) + 1);
                return live::run(vm, method, Some(player), args, kwargs, host);
            }
            let args = signature::bind_in(vm, signature::PLAYER, m, args, kwargs)?;
            call_player_method(vm, slot, m, args, host)
        }
        "menu" => {
            let PyVal::Handle(menu) = receiver else {
                return Err(expected(vm, "a Menu"));
            };
            let args = signature::bind_in(vm, signature::MENU, m, args, kwargs)?;
            call_menu_method(vm, menu, m, args, host)
        }
        "entity" => {
            let Some(NativeObjKind::Entity(handle)) = native_of(vm, &receiver) else {
                return Err(expected(vm, "an Entity"));
            };
            let entity = LiveValue::Entity(handle);
            if let Some(method) = live::method(live::On::Entity, m) {
                return live::run(vm, method, Some(entity), args, kwargs, host);
            }
            signature::bind_in(vm, signature::ENTITY, m, args, kwargs)?;
            let h = server(vm, host, Permission::Entities)?;
            if entity_of(h, handle).is_none() {
                return Ok(PyVal::None);
            }
            if h.live.is_some() {
                live::call(vm, Some(h), "ent_remove", &[entity])?;
            } else {
                let index = index_of(handle);
                h.ask(EngineOp::RemoveEntity { index });
            }
            Ok(PyVal::None)
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("unknown native method '{method}'"),
        )),
    }
}

/// Takes a dictionary, at the top of the file for when the plugin starts. How many texts it has.
fn load_lang(vm: &mut PyVm, host: Option<&mut HostBridge<'_>>, amxx: bool, text: String) -> usize {
    match host {
        Some(h) => load_texts(&mut h.services.lock().lang, amxx, &text),
        None => {
            let found = load_texts(&mut LangCatalog::new(), amxx, &text);
            vm.init_texts.push((amxx, text));
            found
        }
    }
}

/// The number of the shield in `WeaponId`; it is no weapon that lies in a slot.
const SHIELD: i64 = 99;

/// The server, for what needs it and the permission for it.
fn server<'h, 'b>(
    vm: &PyVm,
    host: Option<&'h mut HostBridge<'b>>,
    needs: Permission,
) -> Result<&'h mut HostBridge<'b>, PyError> {
    let h = active(vm, host)?;
    require_perm(vm, h, needs)?;
    Ok(h)
}

/// The server, which is not there yet while a plugin is loaded.
fn active<'h, 'b>(
    vm: &PyVm,
    host: Option<&'h mut HostBridge<'b>>,
) -> Result<&'h mut HostBridge<'b>, PyError> {
    host.ok_or_else(|| {
        let why = "no active host context: this works only in what the server calls, as hooks, \
                   commands and timers, not while the plugin is loaded";
        vm.runtime_err("RuntimeError", why)
    })
}

/// While the plugin is loaded there is no server that says no later: what needs a permission that
/// the plugin does not have is an error in its line. Nothing is said while only the manifest is
/// read, when nobody knows yet what the plugin may do.
pub(crate) fn may_at_load(vm: &PyVm, needs: Permission) -> Result<(), PyError> {
    match vm.permissions {
        Some(all) if !all.contains(needs) => Err(missing_perm(vm, needs)),
        _ => Ok(()),
    }
}

/// As [`require_perm`], but what a plugin asks for while it is loaded needs no permission: files
/// for the players, weapons of its own and timers.
fn may_later(vm: &PyVm, host: Option<&HostBridge<'_>>, needs: Permission) -> Result<(), PyError> {
    host.map_or(Ok(()), |h| require_perm(vm, h, needs))
}

/// As [`require_perm`] with the server and [`may_at_load`] without it.
pub(crate) fn may(
    vm: &PyVm,
    host: Option<&HostBridge<'_>>,
    needs: Permission,
) -> Result<(), PyError> {
    match host {
        Some(h) => require_perm(vm, h, needs),
        None => may_at_load(vm, needs),
    }
}

/// Asks the server whether it can do what is asked for later. Without a game there is nobody to
/// ask.
fn ask_first(
    vm: &mut PyVm,
    h: &mut HostBridge<'_>,
    question: &str,
    args: &[LiveValue],
) -> Result<(), PyError> {
    match h.live.is_some() {
        true => live::call(vm, Some(h), question, args).map(drop),
        false => Ok(()),
    }
}

/// A value that other plugins and tables get as JSON; a text is taken as it is.
fn json_of(vm: &PyVm, value: Option<&PyVal>, usual: &str) -> Result<String, PyError> {
    match value {
        None => Ok(usual.to_string()),
        Some(PyVal::Str(text)) => Ok(text.clone()),
        Some(other) => {
            json_dumps(&vm.heap, other, None, false).map_err(|e| vm.runtime_err("TypeError", e))
        }
    }
}

/// The names of a command decorator: texts, or lists of them.
fn command_names(vm: &PyVm, function: &str, args: &Args<'_>) -> Result<Vec<String>, PyError> {
    let mut names = Vec::new();
    let more = match function {
        "chat_command" => args.get("commands"),
        _ => None,
    };
    for value in args.rest.iter().chain(more) {
        match value {
            PyVal::Str(name) => names.push(name.clone()),
            list => names.extend(vm.all_of(list)?.iter().map(|name| vm.val_to_str(name))),
        }
    }
    if names.iter().any(|name| name.trim().is_empty()) || names.is_empty() {
        let why = format!("{function}() requires at least one command, and none may be empty");
        return Err(vm.runtime_err("ValueError", why));
    }
    Ok(names)
}

/// The `description=` and `flags=` of a command decorator.
fn command_about(vm: &PyVm, args: &Args<'_>) -> Result<(String, u32), PyError> {
    let flags = args.int_or(vm, "flags", 0)?;
    let flags = u32::try_from(flags)
        .map_err(|_| vm.runtime_err("ValueError", "flags takes ADMIN_* numbers"))?;
    Ok((args.text_or(vm, "description", ""), flags))
}

fn decorator(vm: &mut PyVm, kind: PyDecoratorKind) -> Result<PyVal, PyError> {
    let id = vm.alloc(HeapObj::Native(NativeObjKind::Decorator(Box::new(kind))))?;
    Ok(PyVal::Handle(id))
}

/// The permissions of `mod.info`, each of them one that there is.
fn permission_names(vm: &PyVm, value: &PyVal) -> Result<Vec<String>, PyError> {
    let given = match value {
        PyVal::Str(one) => vec![PyVal::Str(one.clone())],
        list => vm.all_of(list)?,
    };
    let mut names = Vec::with_capacity(given.len());
    for name in given {
        let name = vm.val_to_str(&name);
        if !crate::runtime::is_permission(&name) {
            let all: Vec<_> = Permission::ALL_VARIANTS
                .iter()
                .map(|p| p.as_str())
                .collect();
            let why = format!(
                "info(): there is no permission '{name}'; there are {} and http:<host>",
                all.join(", ")
            );
            return Err(vm.runtime_err("ValueError", why));
        }
        names.push(name);
    }
    Ok(names)
}

/// The phase of `mod.hook`: a hook that the server never calls would be dead code.
fn hook_phase(vm: &PyVm, hook: HookId, args: &Args<'_>) -> Result<HookPhase, PyError> {
    let phase = match (args.get("phase"), args.get("post")) {
        (Some(phase), _) => parse_hook_phase(vm, phase)?,
        (None, Some(post)) if vm.is_truthy(post) => HookPhase::Post,
        (None, Some(_)) => HookPhase::Pre,
        (None, None) => default_phase_for_hook(hook),
    };
    if hook.is_called(phase) {
        return Ok(phase);
    }
    let name = hook.as_name();
    let there = [(HookPhase::Pre, "pre"), (HookPhase::Post, "post")];
    let there = there.into_iter().find(|(phase, _)| hook.is_called(*phase));
    let why = match there {
        Some((_, there)) => format!("the hook '{name}' has only the phase \"{there}\""),
        None => format!("the server never calls the hook '{name}'"),
    };
    Err(vm.runtime_err("ValueError", why))
}

/// Loads a file with the map: later the players cannot get it any more.
fn precache(
    vm: &mut PyVm,
    op: EngineOp,
    question: &str,
    file: String,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    match host {
        Some(h) if h.live.is_some() => {
            live::call(vm, Some(h), question, &[LiveValue::Text(file)])?;
        }
        Some(h) => h.ask(op),
        None => vm.init_ops.push(op),
    }
    Ok(PyVal::None)
}

/// Starts a timer of this plugin; the number it is stopped with.
fn start_timer(
    vm: &mut PyVm,
    args: &Args<'_>,
    repeat: bool,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let delay = args.float(vm, "delay_sec")?;
    let arg = clamp32(args.int_or(vm, "arg", 0)?);
    let Some(callback) = args.function(vm, "callback")? else {
        return Err(vm.runtime_err("TypeError", "the callback of a timer must be a function"));
    };
    let local_id = vm.alloc_timer_id();
    let cb_id = vm.next_callback_id();
    let delay_ms = (delay.max(0.001) * 1000.0).round() as u32;
    vm.timer_callbacks.insert(cb_id, callback);
    vm.timer_id_to_cb.insert(local_id, cb_id);
    match host {
        Some(h) => h.timers.push(TimerRequest {
            local_id,
            delay_ms,
            repeat,
            cb_id,
            arg,
        }),
        None => vm.startup_timers.push(RegisteredStartupTimer {
            local_id,
            delay_ms,
            repeat,
            cb_id,
            arg,
        }),
    }
    Ok(PyVal::Int(i64::from(local_id)))
}

fn call_mod_method(
    vm: &mut PyVm,
    method: &str,
    args: Args<'_>,
    mut host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    match method {
        // --- Decorators ---
        "info" => {
            let text = |name: &str| args.get(name).map(|v| vm.val_to_str(v));
            let permissions = args.get("permissions");
            let permissions = permissions.map(|v| permission_names(vm, v)).transpose()?;
            let fuel = match args.get("fuel_per_frame") {
                Some(_) => Some(args.int(vm, "fuel_per_frame")?.max(1_000) as u64),
                None => None,
            };
            let patch = PyPluginMeta {
                id: text("id"),
                name: text("name"),
                version: text("version"),
                author: text("author"),
                description: text("description"),
                permissions,
                fuel_per_frame: fuel,
            };
            if patch.permissions.as_ref().is_some_and(Vec::is_empty) {
                // It may do nothing, so what it does while it is loaded is an error already.
                vm.permissions.get_or_insert(cs_mod_api::Permissions::NONE);
            }
            // Apply immediately so standalone `mod.info(...)` works, AND return identity decorator!
            merge_meta(&mut vm.meta, patch.clone());
            decorator(vm, PyDecoratorKind::Info(patch))
        }
        "hook" => {
            let hook = parse_hook_id(vm, args.given("hook").unwrap_or(&PyVal::None))?;
            let phase = hook_phase(vm, hook, &args)?;
            let priority = clamp32(args.int_or(vm, "priority", 0)?);
            let only = match args.get("only") {
                None => Vec::new(),
                Some(_) if hook != HookId::LogEvent && only_call(hook).is_none() => {
                    let why = "`only` is for hooks about messages, entities and log lines";
                    return Err(vm.runtime_err("TypeError", why));
                }
                Some(PyVal::Str(name)) => vec![name.clone()],
                Some(names) => {
                    let names = vm.to_vec(names)?;
                    names.iter().map(|name| vm.val_to_str(name)).collect()
                }
            };
            check_only(vm, hook, &only)?;
            let hook = PyDecoratorKind::Hook {
                hook,
                phase,
                priority,
                only,
            };
            decorator(vm, hook)
        }
        "chat_command" => {
            let (description, flags) = command_about(vm, &args)?;
            let command = PyDecoratorKind::ChatCommand {
                commands: command_names(vm, method, &args)?,
                suppress: args.flag(vm, "suppress", true),
                description,
                flags,
            };
            decorator(vm, command)
        }
        "console_command" => {
            let (description, flags) = command_about(vm, &args)?;
            let command = PyDecoratorKind::ConsoleCommand {
                commands: command_names(vm, method, &args)?,
                description,
                flags,
            };
            decorator(vm, command)
        }
        "timer" => {
            may_later(vm, host.as_deref(), Permission::Timers)?;
            let timer = PyDecoratorKind::Timer {
                interval_sec: args.float(vm, "interval")?,
                repeat: args.flag(vm, "repeat", true),
                arg: clamp32(args.int_or(vm, "arg", 0)?),
            };
            decorator(vm, timer)
        }
        "export_fn" => {
            may(vm, host.as_deref(), Permission::Rpc)?;
            let name = args.text(vm, "name")?;
            let export = PyDecoratorKind::ExportFn { name };
            match args.function(vm, "callback")? {
                Some(callback) => apply_decorator(vm, export, vec![callback], host),
                None => decorator(vm, export),
            }
        }
        "on_event" | "subscribe_event" => {
            may(vm, host.as_deref(), Permission::Rpc)?;
            let event_name = args.text(vm, "event_name")?;
            let event = PyDecoratorKind::OnEvent { event_name };
            match args.function(vm, "callback")? {
                Some(callback) => apply_decorator(vm, event, vec![callback], host),
                None => decorator(vm, event),
            }
        }

        // --- Runtime Queries & Actions ---
        "players" | "all_players" => {
            let only_active = method == "players";
            let alive_only = args.flag(vm, "alive_only", false);
            let team = args.get("team").map(|t| team_of(vm, "team", t));
            let team = team.transpose()?.map(|t| t as u8);
            let clients = host.as_deref().map(|h| &h.snapshot.clients);
            let slots: Vec<u8> = clients
                .into_iter()
                .flatten()
                .filter(|c| !only_active || c.active)
                .filter(|c| !alive_only || c.alive)
                .filter(|c| team.is_none_or(|t| c.team == t))
                .map(|c| c.slot)
                .collect();
            let mut out = Vec::with_capacity(slots.len());
            for slot in slots {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Player(slot)))?;
                out.push(PyVal::Handle(id));
            }
            let lid = vm.alloc(HeapObj::List(out))?;
            Ok(PyVal::Handle(lid))
        }
        "player" => {
            let Ok(slot) = u8::try_from(args.int(vm, "slot")?) else {
                return Ok(PyVal::None);
            };
            let exists = host
                .as_deref()
                .is_some_and(|h| h.snapshot.client(slot).is_some());
            if !exists {
                return Ok(PyVal::None);
            }
            let id = vm.alloc(HeapObj::Native(NativeObjKind::Player(slot)))?;
            Ok(PyVal::Handle(id))
        }
        "entity" => {
            let Ok(index) = u16::try_from(args.int(vm, "index")?) else {
                return Ok(PyVal::None);
            };
            let ent = host.as_deref().and_then(|h| h.snapshot.entity(index));
            let Some(handle) = ent.map(EntitySnap::handle) else {
                return Ok(PyVal::None);
            };
            let id = vm.alloc(HeapObj::Native(NativeObjKind::Entity(handle)))?;
            Ok(PyVal::Handle(id))
        }
        "entities" => {
            let class = args.get("classname").map(|v| vm.val_to_str(v));
            let entities = host.as_deref().map(|h| h.snapshot.entities.values());
            let handles: Vec<i64> = entities
                .into_iter()
                .flatten()
                .filter(|e| class.as_deref().is_none_or(|c| e.classname == c))
                .map(EntitySnap::handle)
                .collect();
            let mut out = Vec::with_capacity(handles.len());
            for handle in handles {
                let id = vm.alloc(HeapObj::Native(NativeObjKind::Entity(handle)))?;
                out.push(PyVal::Handle(id));
            }
            let lid = vm.alloc(HeapObj::List(out))?;
            Ok(PyVal::Handle(lid))
        }
        "precache_model" | "precache_generic" => {
            let file = args.text(vm, "file")?;
            let op = EngineOp::PrecacheFile(match method {
                "precache_model" => PluginFile::Model(file.clone()),
                _ => PluginFile::Generic(file.clone()),
            });
            let question = match method {
                "precache_model" => "model_load",
                _ => "file_load",
            };
            may_later(vm, host.as_deref(), Permission::Entities)?;
            precache(vm, op, question, file, host)
        }
        "remove_entity" => {
            let index = args.entity(vm, "index")?;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::RemoveEntity { index });
            Ok(PyVal::None)
        }
        "menu" => make_menu_obj(vm, args),
        "chat_all" | "say_all" => {
            let text = args.text(vm, "text")?;
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::SayText { slot: None, text });
            Ok(PyVal::None)
        }
        "print_all" => {
            let text = args.text(vm, "text")?;
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::PrintAll { text });
            Ok(PyVal::None)
        }
        "center_print" => {
            let text = args.text(vm, "text")?;
            let slot = args.slot_or_none(vm, "slot")?;
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::CenterPrint { slot, text });
            Ok(PyVal::None)
        }
        "hud" => {
            let slot = args.slot_or_none(vm, "slot")?;
            emit_hud_message(vm, slot, &args, host)
        }
        "dhud" => {
            let slot = args.slot_or_none(vm, "slot")?;
            emit_dhud_message(vm, slot, &args, host)
        }
        "screen_fade" => {
            let slot = args.slot_or_none(vm, "slot")?;
            emit_screen_fade(vm, slot, &args, host)
        }
        "screen_shake" => {
            let slot = args.slot_or_none(vm, "slot")?;
            emit_screen_shake(vm, slot, &args, host)
        }
        "tr" => {
            let slot = args.slot_or_none(vm, "slot")?;
            translate_for_slot(vm, slot, &args, host.as_deref())
        }
        "load_lang_toml" => {
            let text = args.text(vm, "src")?;
            Ok(PyVal::Int(load_lang(vm, host, false, text) as i64))
        }
        "load_lang_amxx" => {
            let text = args.text(vm, "src")?;
            Ok(PyVal::Int(load_lang(vm, host, true, text) as i64))
        }
        "cvar" => {
            let name = args.text(vm, "name")?;
            let value = host.as_deref().and_then(|h| h.snapshot.cvar(&name));
            let value = value.cloned();
            Ok(PyVal::Str(value.unwrap_or_else(|| {
                args.get("default")
                    .map_or_else(String::new, |v| live::cvars::text_of(vm, v))
            })))
        }
        "cvar_float" => {
            let name = args.text(vm, "name")?;
            let default = args.float_or(vm, "default", 0.0)?;
            let val = host
                .as_deref()
                .and_then(|h| h.snapshot.cvar(&name))
                .and_then(|s| s.trim().parse::<f64>().ok())
                .unwrap_or(default);
            Ok(PyVal::Float(val))
        }
        "cvar_int" => {
            let name = args.text(vm, "name")?;
            let default = args.int_or(vm, "default", 0)?;
            let val = host
                .as_deref()
                .and_then(|h| h.snapshot.cvar(&name))
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(default);
            Ok(PyVal::Int(val))
        }
        "set_cvar" => {
            let name = args.text(vm, "name")?;
            let value = live::cvars::text_of(vm, args.given("value").unwrap_or(&PyVal::None));
            may(vm, host.as_deref(), Permission::Cvars)?;
            let op = EngineOp::SetCvar { name, value };
            match host {
                Some(h) => h.ask(op),
                None => vm.init_ops.push(op),
            }
            Ok(PyVal::None)
        }
        "set_timer" => {
            may_later(vm, host.as_deref(), Permission::Timers)?;
            let repeat = args.flag(vm, "repeat", false);
            start_timer(vm, &args, repeat, host)
        }
        "after" | "repeat" => {
            may_later(vm, host.as_deref(), Permission::Timers)?;
            start_timer(vm, &args, method == "repeat", host)
        }
        "cancel_timer" => {
            let id = args.int(vm, "timer_id")?;
            let id = u32::try_from(id).ok().filter(|id| *id > 0).ok_or_else(|| {
                let why = "cancel_timer(): timer_id must be a number that set_timer gave";
                vm.runtime_err("ValueError", why)
            })?;
            if let Some(cb_id) = vm.timer_id_to_cb.remove(&id) {
                vm.timer_callbacks.remove(&cb_id);
                vm.startup_timers.retain(|t| t.local_id != id);
                if let Some(h) = host.as_deref_mut() {
                    h.timers.retain(|t| t.local_id != id);
                }
            }
            if let Some(h) = host {
                require_perm(vm, h, Permission::Timers)?;
                h.cancel_timers.push(id);
            }
            Ok(PyVal::None)
        }
        "register_custom_weapon" => {
            let spec = match args.given("spec").and_then(|v| spec_of(vm, v)) {
                Some(spec) => spec,
                None => {
                    let given = args.given("spec").unwrap_or(&PyVal::None);
                    let what = "register_custom_weapon(): spec";
                    return Err(signature::not(vm, what, "a CustomWeapon", given));
                }
            };
            register_weapon(vm, spec, host)?;
            Ok(PyVal::None)
        }
        "call_fn" => {
            let name = args.text(vm, "name")?;
            let h = server(vm, host, Permission::Rpc)?;
            live::call_fn(vm, &name, &args.rest, h)
        }
        "emit_event" => {
            let event_name = args.text(vm, "event_name")?;
            let payload_json = json_of(vm, args.get("payload"), "")?;
            let h = server(vm, host, Permission::Rpc)?;
            h.ask(EngineOp::RpcEmitEvent(RpcEmitEventSpec {
                event_name,
                payload_json: payload_json.clone(),
                args: vec![RpcValue::Str(payload_json)],
            }));
            Ok(PyVal::None)
        }
        "http_post_json" => {
            let url = args.text(vm, "url")?;
            let body = json_of(vm, args.get("body"), "{}")?;
            if body.len() > WEBHOOK_MAX_REQUEST_BYTES {
                return Err(vm.runtime_err("ValueError", "webhook JSON body exceeds 64 KiB cap"));
            }
            let callback = args.function(vm, "callback")?;
            let h = server(vm, host, Permission::Http)?;
            let parsed = parse_webhook_url(&url).map_err(|e| vm.runtime_err("ValueError", e))?;
            if !is_host_allowed(h.http_hosts, &parsed.host, parsed.port) {
                return Err(vm.runtime_err(
                    "PermissionError",
                    format!("host '{}' is not in http:<host> allowlist", parsed.host),
                ));
            }
            let callback_id = callback.map_or(0, |callback| {
                let id = vm.next_callback_id();
                vm.webhook_callbacks.insert(id, callback);
                id
            });
            h.ask(EngineOp::HttpPostJson(HttpPostJsonSpec {
                url,
                body,
                callback_id,
            }));
            Ok(PyVal::Bool(true))
        }
        "precache_sound" | "register_sound" => {
            let sample = args.text(vm, "sample")?;
            let op = EngineOp::PrecacheSound {
                sample: sample.clone(),
            };
            may_later(vm, host.as_deref(), Permission::Sound)?;
            precache(vm, op, "sound_load", sample, host)
        }
        "emit_sound" => {
            let ent_index = args.entity(vm, "ent_index")?;
            let h = server(vm, host, Permission::Sound)?;
            emit_sound(vm, ent_index, &args, h)
        }
        "change_level" => {
            let map = args.text(vm, "map_name")?;
            let h = server(vm, host, Permission::Commands)?;
            h.ask(EngineOp::ChangeLevel { map });
            Ok(PyVal::None)
        }
        "server_exec" => {
            let line = args.text(vm, "line")?;
            let h = server(vm, host, Permission::Commands)?;
            h.ask(EngineOp::ServerExec { line });
            Ok(PyVal::None)
        }
        "trace_fraction" => {
            let start = args.place(vm, "start")?;
            let end = args.place(vm, "end")?;
            let Some(h) = host else {
                return Ok(PyVal::Float(1.0));
            };
            require_perm(vm, h, Permission::Traces)?;
            let fraction = h.snapshot.collision.as_ref().map_or(1.0, |coll| {
                let (start, end) = (start.into(), end.into());
                let hull = cs_pm::collision::Hull::Point;
                coll.trace_world(start, end, hull).fraction
            });
            Ok(PyVal::Float(f64::from(fraction)))
        }
        "stand_spot" => {
            let point = args.place(vm, "point")?;
            let max_drop = args.float_or(vm, "max_drop", 64.0)? as f32;
            let Some(h) = host else {
                return Ok(py_vec3(point));
            };
            require_perm(vm, h, Permission::Traces)?;
            Ok(match h.snapshot.stand_spot(point, max_drop) {
                StandSpot::At(origin) => py_vec3(origin),
                StandSpot::Unknown => py_vec3(point),
                StandSpot::Blocked => PyVal::None,
            })
        }
        "walk_area" => {
            let (mins, maxs) = (args.place(vm, "mins")?, args.place(vm, "maxs")?);
            let max_distance = args.float(vm, "max_distance")? as f32;
            let spacing = args.float_or(vm, "spacing", 0.0)? as f32;
            let spots = match host {
                Some(h) => {
                    require_perm(vm, h, Permission::Traces)?;
                    h.snapshot
                        .walk_area_apart(mins, maxs, max_distance, spacing)
                }
                None => Vec::new(),
            };
            let mut out = Vec::with_capacity(spots.len());
            for spot in spots {
                let dict = vm.alloc(HeapObj::Dict(vec![
                    (PyKey::Str("origin".to_string()), py_vec3(spot.origin)),
                    (
                        PyKey::Str("distance".to_string()),
                        PyVal::Float(f64::from(spot.distance)),
                    ),
                    (
                        PyKey::Str("parent".to_string()),
                        PyVal::Int(i64::from(spot.parent)),
                    ),
                ]))?;
                out.push(PyVal::Handle(dict));
            }
            let list = vm.alloc(HeapObj::List(out))?;
            Ok(PyVal::Handle(list))
        }
        "log" => {
            let texts: Vec<_> = args.rest.iter().map(|v| vm.val_to_str(v)).collect();
            let logs = match host {
                Some(h) => &mut h.logs,
                None => &mut vm.pending_logs,
            };
            if logs.len() < 128 {
                logs.push(texts.join(" "));
            }
            Ok(PyVal::None)
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Mod' object has no attribute '{method}'"),
        )),
    }
}

fn call_vfx_method(
    vm: &mut PyVm,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let h = server(vm, host, Permission::Vfx)?;
    let slot = args.slot_or_none(vm, "slot")?;
    let mut send = |op| {
        h.ask(EngineOp::EmitVfx(op));
        Ok(PyVal::None)
    };
    match method {
        "shockwave_ring" => send(VfxOp::ShockwaveRing {
            origin: args.place(vm, "origin")?,
            radius: args.float_or(vm, "radius", 200.0)? as f32,
            rgba: args.rgba_or(vm, "rgba", [0, 200, 255, 255])?,
            life_decisec: args.byte_or(vm, "life", 10, 1)?,
            width: args.byte_or(vm, "width", 16, 1)?,
            slot,
        }),
        "laser_beam" => send(VfxOp::LaserBeam {
            start: args.place(vm, "start")?,
            end: args.place(vm, "end")?,
            rgba: args.rgba_or(vm, "rgba", [255, 0, 0, 255])?,
            life_decisec: args.byte_or(vm, "life", 10, 1)?,
            width: args.byte_or(vm, "width", 10, 1)?,
            noise: args.byte_or(vm, "noise", 0, 0)?,
            slot,
        }),
        "follow_trail" => send(VfxOp::FollowTrail {
            ent_index: args.entity(vm, "ent_index")?,
            rgba: args.rgba_or(vm, "rgba", [0, 255, 0, 255])?,
            life_decisec: args.byte_or(vm, "life", 15, 1)?,
            width: args.byte_or(vm, "width", 6, 1)?,
            slot,
        }),
        "kill_beam" => send(VfxOp::KillBeam {
            ent_index: args.entity(vm, "ent_index")?,
            slot,
        }),
        "aura_light" => send(VfxOp::AuraLight {
            origin: args.place(vm, "origin")?,
            radius: args.byte_or(vm, "radius", 20, 1)?,
            rgb: args.rgb_or(vm, "rgb", [255, 215, 0])?,
            life_decisec: args.byte_or(vm, "life", 10, 1)?,
            decay: args.byte_or(vm, "decay", 15, 0)?,
            slot,
        }),
        "sparks" => send(VfxOp::Sparks {
            origin: args.place(vm, "origin")?,
            slot,
        }),
        "implosion" => send(VfxOp::Implosion {
            origin: args.place(vm, "origin")?,
            radius: args.byte_or(vm, "radius", 100, 1)?,
            count: args.byte_or(vm, "count", 20, 1)?,
            life_decisec: args.byte_or(vm, "life", 10, 1)?,
            slot,
        }),
        "teleport_splash" => send(VfxOp::TeleportSplash {
            origin: args.place(vm, "origin")?,
            slot,
        }),
        "lava_splash" => send(VfxOp::LavaSplash {
            origin: args.place(vm, "origin")?,
            slot,
        }),
        "explosion" => send(VfxOp::Explosion {
            origin: args.place(vm, "origin")?,
            scale: args.byte_or(vm, "scale", 30, 1)?,
            flags: args.byte_or(vm, "flags", 0, 0)?,
            slot,
        }),
        "blood_stream" => send(VfxOp::BloodStream {
            origin: args.place(vm, "origin")?,
            dir: args.place(vm, "direction")?,
            color: args.byte_or(vm, "color", 70, 0)?,
            speed: args.byte_or(vm, "speed", 120, 0)?,
            slot,
        }),
        "world_decal" => send(VfxOp::WorldDecal {
            origin: args.place(vm, "origin")?,
            decal_name: args.text(vm, "decal_name")?,
            slot,
        }),
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Vfx' has no attribute '{method}'"),
        )),
    }
}

fn call_storage_method(
    vm: &mut PyVm,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let h = server(vm, host, Permission::Storage)?;
    match method {
        "get" => {
            let value = h.storage_get(&args.text(vm, "key")?).map(PyVal::Str);
            let default = args.given("default").cloned();
            Ok(value.or(default).unwrap_or(PyVal::None))
        }
        "set" => {
            let value = args.given("value").unwrap_or(&PyVal::None);
            h.storage_set(args.text(vm, "key")?, vm.val_to_str(value));
            Ok(PyVal::None)
        }
        "delete" | "remove" | "pop" => {
            let existed = h.storage_delete(args.text(vm, "key")?);
            Ok(PyVal::Bool(existed))
        }
        "keys" => {
            let keys = h.storage_snapshot_map().into_keys();
            let id = vm.alloc(HeapObj::List(keys.map(PyVal::Str).collect()))?;
            Ok(PyVal::Handle(id))
        }
        "items" => {
            let pairs = h.storage_snapshot_map().into_iter();
            let pairs = pairs.map(|(k, v)| PyVal::tuple(vec![PyVal::Str(k), PyVal::Str(v)]));
            let id = vm.alloc(HeapObj::List(pairs.collect()))?;
            Ok(PyVal::Handle(id))
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Storage' has no attribute '{method}'"),
        )),
    }
}

/// One line of a leaderboard as a dict; `total` is how many there are.
fn leaderboard_row(
    vm: &mut PyVm,
    entry: LeaderboardEntry,
    total: Option<usize>,
) -> Result<PyVal, PyError> {
    let mut row = vec![("rank", PyVal::Int(entry.rank as i64))];
    row.extend(total.map(|total| ("total", PyVal::Int(total as i64))));
    row.extend([
        ("key", PyVal::Str(entry.key)),
        ("score", PyVal::Float(entry.score)),
        ("payload", PyVal::Str(entry.payload_json)),
    ]);
    let row = row.into_iter().map(|(k, v)| (PyKey::Str(k.to_string()), v));
    let id = vm.alloc(HeapObj::Dict(row.collect()))?;
    Ok(PyVal::Handle(id))
}

fn call_leaderboard_method(
    vm: &mut PyVm,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let h = server(vm, host, Permission::Storage)?;
    let table = args.text(vm, "table")?;
    match method {
        "upsert" => {
            let key = args.text(vm, "key")?;
            let score = args.float(vm, "score")?;
            let payload = json_of(vm, args.get("payload"), "")?;
            let mut services = h.services.lock();
            if !services.leaderboards.upsert(&table, key, score, payload) {
                return Err(vm.runtime_err("ValueError", "leaderboard.upsert(): they are full"));
            }
            Ok(PyVal::None)
        }
        "rank" => {
            let key = args.text(vm, "key")?;
            let found = h.services.lock().leaderboards.rank(&table, &key);
            match found {
                Some((entry, total)) => leaderboard_row(vm, entry, Some(total)),
                None => Ok(PyVal::None),
            }
        }
        "top" => {
            let offset = args.int_or(vm, "offset", 0)?.max(0) as usize;
            let limit = args.int_or(vm, "limit", 15)?.clamp(1, 200) as usize;
            let rows = h.services.lock().leaderboards.top(&table, offset, limit);
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(leaderboard_row(vm, row, None)?);
            }
            let id = vm.alloc(HeapObj::List(out))?;
            Ok(PyVal::Handle(id))
        }
        "count" => {
            let count = h.services.lock().leaderboards.count(&table);
            Ok(PyVal::Int(count as i64))
        }
        "remove" => {
            let key = args.text(vm, "key")?;
            let existed = h.services.lock().leaderboards.remove(&table, &key);
            Ok(PyVal::Bool(existed))
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Leaderboard' has no attribute '{method}'"),
        )),
    }
}

/// The menu behind an object of `Menu`.
fn menu_of(vm: &mut PyVm, menu: ObjId) -> Result<&mut PyMenuObj, PyError> {
    let missing = vm.runtime_err("TypeError", "expected a Menu");
    match vm.heap.get_mut(menu) {
        Some(HeapObj::Native(NativeObjKind::Menu(m))) => Ok(m),
        _ => Err(missing),
    }
}

/// `page` and `time` of the methods that show a menu.
fn page_and_time(vm: &PyVm, args: &Args<'_>) -> Result<(u16, i8), PyError> {
    let page = args.int_or(vm, "page", 0)?.clamp(0, u16::MAX.into()) as u16;
    let time = args.int_or(vm, "time", -1)?.clamp(-1, 127) as i8;
    Ok((page, time))
}

fn call_menu_method(
    vm: &mut PyVm,
    menu: ObjId,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    match method {
        "add_item" => {
            let label = args.text(vm, "label")?;
            let info = args.text_or(vm, "info", &label);
            let item = MenuItemSpec::selectable(label, info, args.flag(vm, "enabled", true));
            menu_of(vm, menu)?.items.push(item);
            Ok(PyVal::Handle(menu))
        }
        "add_blank" => {
            menu_of(vm, menu)?.items.push(MenuItemSpec::blank());
            Ok(PyVal::Handle(menu))
        }
        "add_text" => {
            let label = args.text(vm, "label")?;
            menu_of(vm, menu)?.items.push(MenuItemSpec::text(label));
            Ok(PyVal::Handle(menu))
        }
        "set_labels" => {
            let label = |name: &str| args.get(name).map(|v| vm.val_to_str(v));
            let (back, next, exit) = (label("back"), label("next"), label("exit"));
            let m = menu_of(vm, menu)?;
            m.back_label = back.or(m.back_label.take());
            m.next_label = next.or(m.next_label.take());
            m.exit_label = exit.or(m.exit_label.take());
            Ok(PyVal::Handle(menu))
        }
        "show" | "display" => {
            let slot = args.slot(vm, "player")?;
            let page_and_time = page_and_time(vm, &args)?;
            show_menu_to_slot(vm, menu, slot, page_and_time, host)
        }
        "destroy" => {
            let m = menu_of(vm, menu)?;
            m.created_id = None;
            let shown = std::mem::take(&mut m.shown);
            if let Some(h) = host {
                let menus = &mut h.services.lock().menus;
                shown.into_iter().for_each(|id| {
                    menus.destroy_menu(id);
                });
            }
            Ok(PyVal::None)
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Menu' has no attribute '{method}'"),
        )),
    }
}

/// Makes a server menu of a `Menu` and shows it. The server takes it away again when the player does
/// not look at it any more; the functions of those that are gone go here.
fn show_menu_to_slot(
    vm: &mut PyVm,
    menu: ObjId,
    slot: u8,
    (page, time_sec): (u16, i8),
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let h = server(vm, host, Permission::Menus)?;
    {
        let menus = &h.services.lock().menus;
        vm.menu_callbacks
            .retain(|id, _| menus.has_callback(&h.mod_id, *id));
        menu_of(vm, menu)?
            .shown
            .retain(|id| menus.menu(*id).is_some());
    }
    let m = menu_of(vm, menu)?.clone();
    let callback_id = m.callback.map_or(0, |callback| {
        let id = vm.next_callback_id();
        vm.menu_callbacks.insert(id, callback);
        id
    });
    let spec = MenuCreateSpec {
        title: m.title,
        items: m.items,
        callback_id,
        callback_name: String::new(),
        back_label: m.back_label,
        next_label: m.next_label,
        exit_label: m.exit_label,
        per_page: m.per_page,
        allow_exit: m.allow_exit,
        number_color: m.number_color,
    };
    let menu_id = {
        let mut services = h.services.lock();
        let owner = (h.mod_id.clone(), h.runtime_kind);
        let menu_id = services.menus.create_menu(owner.0, owner.1, 0, spec);
        services.menus.show_once(menu_id);
        menu_id
    };
    let m = menu_of(vm, menu)?;
    m.created_id = Some(menu_id);
    m.shown.push(menu_id);
    h.ask(EngineOp::MenuDisplay(MenuDisplaySpec {
        slot,
        menu_id,
        page,
        time_sec,
    }));
    Ok(PyVal::Int(i64::from(menu_id)))
}

/// A team as a number of `Team`, "t", "ct", "spec" or a longer name.
pub(crate) fn team_of(vm: &PyVm, what: &str, value: &PyVal) -> Result<TeamKind, PyError> {
    const TEAMS: &str = "\"t\", \"ct\", \"spec\" or a number of Team, 0 to 3";
    let team = match value {
        PyVal::Int(number @ 0..=3) => Some(TeamKind::from_i32(*number as i32)),
        PyVal::Int(_) => None,
        PyVal::Str(name) => TeamKind::parse(name),
        other => return Err(signature::not(vm, what, TEAMS, other)),
    };
    team.ok_or_else(|| {
        let why = format!("{what} is {TEAMS}, not {}", vm.val_to_repr(value));
        vm.runtime_err("ValueError", why)
    })
}

/// The number of a weapon that a player can carry, 0 for the one in the hands.
fn weapon_number(vm: &PyVm, args: &Args<'_>) -> Result<u8, PyError> {
    let number = args.int_or(vm, "weapon_id", 0)?;
    u8::try_from(number)
        .ok()
        .filter(|n| *n <= 30)
        .ok_or_else(|| {
            let why = format!(
                "weapon_id is a number of WeaponId, 1 to 30, or 0 for the weapon in the hands, \
                 not {number}"
            );
            vm.runtime_err("ValueError", why)
        })
}

fn call_player_method(
    vm: &mut PyVm,
    slot: u8,
    method: &str,
    args: Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let index = u16::from(slot) + 1;
    match method {
        "tr" => translate_for_slot(vm, Some(slot), &args, host.as_deref()),
        "has_flag" => {
            let wanted = args.text(vm, "flag")?;
            let Some(h) = host else {
                return Ok(PyVal::Bool(false));
            };
            let seen = h.snapshot.client(slot).map_or(0, |c| c.admin_flags);
            let given = h.services.lock().admins.player_flags(slot).bits();
            let has = AdminFlags::from_bits(seen | given);
            let all = !wanted.is_empty() && wanted.chars().all(|flag| has.has_char(flag));
            Ok(PyVal::Bool(all))
        }
        "has_weapon" => {
            let id = args.int(vm, "weapon_id")?;
            if id == SHIELD {
                let player = [LiveValue::Entity(index.into())];
                let has = live::call(vm, host, "player_has_shield", &player)?;
                return live::yes_no(vm, has);
            }
            let client = host.as_deref().and_then(|h| h.snapshot.client(slot));
            let has = u8::try_from(id).ok().filter(|id| *id > 0).zip(client);
            Ok(PyVal::Bool(has.is_some_and(|(id, c)| {
                c.active_weapon == id
                    || c.weapon_clips.contains_key(&id)
                    || c.weapon_bpammo.get(&id).copied().unwrap_or(0) > 0
            })))
        }
        "weapon_clip" => {
            let id = args.int_or(vm, "weapon_id", 0)?;
            let client = host.as_deref().and_then(|h| h.snapshot.client(slot));
            let clip = client.and_then(|c| match u8::try_from(id) {
                Ok(0) => Some(c.clip),
                Ok(id) => c.weapon_clips.get(&id).copied(),
                Err(_) => None,
            });
            Ok(PyVal::Int(clip.unwrap_or(-1).into()))
        }
        "bpammo_of" | "get_bpammo" => {
            let id = args.int_or(vm, "weapon_id", 0)?;
            let client = host.as_deref().and_then(|h| h.snapshot.client(slot));
            let ammo = client.and_then(|c| match u8::try_from(id) {
                Ok(0) => Some(c.bpammo),
                Ok(id) => c.weapon_bpammo.get(&id).copied(),
                Err(_) => None,
            });
            Ok(PyVal::Int(ammo.unwrap_or(0).into()))
        }
        "set_health" => {
            let health = args.float(vm, "hp")? as f32;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerHealth { slot, health });
            Ok(PyVal::None)
        }
        "set_max_health" => {
            let max_health = args.float(vm, "hp")? as f32;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerMaxHealth { slot, max_health });
            Ok(PyVal::None)
        }
        "set_armor" => {
            let armor = clamp32(args.int(vm, "amount")?.max(0));
            let kind = match args.int_or(vm, "kind", if armor > 0 { 2 } else { 0 })? {
                kind @ 0..=2 => ArmorKind::from_i32(kind as i32),
                kind => {
                    let why = format!(
                        "set_armor(): kind is Armor.NONE, Armor.KEVLAR or Armor.VESTHELM, not {kind}"
                    );
                    return Err(vm.runtime_err("ValueError", why));
                }
            };
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerArmor { slot, armor, kind });
            Ok(PyVal::None)
        }
        "set_money" => {
            let amount = clamp32(args.int(vm, "amount")?.max(0));
            let flash = args.flag(vm, "flash", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerMoney {
                slot,
                amount,
                flash,
            });
            Ok(PyVal::None)
        }
        "add_money" => {
            let delta = clamp32(args.int(vm, "delta")?);
            let flash = args.flag(vm, "flash", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::AddPlayerMoney { slot, delta, flash });
            Ok(PyVal::None)
        }
        "reset_score" => {
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerScore {
                slot,
                frags: 0,
                deaths: 0,
            });
            Ok(PyVal::None)
        }
        "set_score" => {
            let frags = clamp32(args.int(vm, "frags")?);
            let deaths = clamp32(args.int(vm, "deaths")?);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerScore {
                slot,
                frags,
                deaths,
            });
            Ok(PyVal::None)
        }
        "set_team" => {
            let team = args.given("team").unwrap_or(&PyVal::None);
            let team = team_of(vm, "set_team(): team", team)?;
            let model_class = match args.get("model_class") {
                Some(_) => Some(args.int(vm, "model_class")?.clamp(0, 255) as u8),
                None => None,
            };
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerTeam {
                slot,
                team,
                model_class,
            });
            Ok(PyVal::None)
        }
        "give_item" => {
            let item = args.text(vm, "item_name")?;
            let h = server(vm, host, Permission::Entities)?;
            ask_first(vm, h, "item_known", &[item.as_str().into()])?;
            h.ask(EngineOp::GiveItem { slot, item });
            Ok(PyVal::None)
        }
        "give_custom_weapon" => {
            let own = args.given("id_name").and_then(|v| spec_of(vm, v));
            let id_name = match own {
                Some(spec) => spec.id_name,
                None => args.text(vm, "id_name")?,
            };
            let h = active(vm, host)?;
            if !(h.has_perm(Permission::Weapons) || h.has_perm(Permission::Entities)) {
                return Err(vm.runtime_err("PermissionError", "weapons permission required"));
            }
            h.ask(EngineOp::GiveCustomWeapon { slot, id_name });
            Ok(PyVal::None)
        }
        "strip_weapons" => {
            let keep_knife = args.flag(vm, "keep_knife", false);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::StripUserWeapons { slot });
            if keep_knife {
                let item = "weapon_knife".to_string();
                h.ask(EngineOp::GiveItem { slot, item });
            }
            Ok(PyVal::None)
        }
        "set_weapon_clip" => {
            let weapon_id = weapon_number(vm, &args)?;
            let clip = clamp32(args.int(vm, "clip")?.max(0));
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetWeaponClip {
                slot,
                weapon_id,
                clip,
            });
            Ok(PyVal::None)
        }
        "set_bpammo" => {
            let weapon_id = weapon_number(vm, &args)?;
            let amount = clamp32(args.int(vm, "amount")?.max(0));
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetUserBpAmmo {
                slot,
                weapon_id,
                amount,
            });
            Ok(PyVal::None)
        }
        "set_defuser" => {
            let has = args.flag(vm, "has", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetUserDefuser { slot, has });
            Ok(PyVal::None)
        }
        "set_nvg" => {
            let has = args.flag(vm, "has", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetUserNvg { slot, has });
            Ok(PyVal::None)
        }
        "drop_slot" => {
            let inv_slot = args.int(vm, "inv_slot")?.clamp(0, 255) as u8;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::DropSlot { slot, inv_slot });
            Ok(PyVal::None)
        }
        "slap" => {
            let power = clamp32(args.int_or(vm, "damage", 0)?.max(0));
            let random_dir = args.flag(vm, "random_dir", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SlapPlayer {
                slot,
                power,
                random_dir,
            });
            Ok(PyVal::None)
        }
        "slay" => {
            let preserve_frags = args.flag(vm, "preserve_frags", false);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SlayPlayer {
                slot,
                preserve_frags,
            });
            Ok(PyVal::None)
        }
        "respawn" => {
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::RespawnPlayer { slot });
            Ok(PyVal::None)
        }
        "damage" => {
            let damage = args.float(vm, "amount")?.max(0.0) as f32;
            let attacker = args.slot_or_none(vm, "attacker")?;
            let bits = args.int_or(vm, "bits", 0)? as u32;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::DamagePlayer {
                victim: slot,
                attacker,
                damage,
                bits,
            });
            Ok(PyVal::None)
        }
        "set_godmode" => {
            let enabled = args.flag(vm, "enabled", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerGodmode { slot, enabled });
            Ok(PyVal::None)
        }
        "set_noclip" => {
            let enabled = args.flag(vm, "enabled", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerNoclip { slot, enabled });
            Ok(PyVal::None)
        }
        "set_maxspeed" => {
            let maxspeed = args.float(vm, "speed")? as f32;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerMaxspeed { slot, maxspeed });
            Ok(PyVal::None)
        }
        "set_gravity" => {
            let gravity = args.float(vm, "gravity")? as f32;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerGravity { slot, gravity });
            Ok(PyVal::None)
        }
        "set_footsteps" => {
            let silent = args.flag(vm, "silent", true);
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetPlayerFootsteps { slot, silent });
            Ok(PyVal::None)
        }
        "set_rendering" => {
            let op = EngineOp::SetPlayerRendering {
                slot,
                fx: args.byte_or(vm, "fx", 0, 0)?,
                rgb: args.rgb_or(vm, "rgb", [255; 3])?,
                mode: args.byte_or(vm, "mode", 0, 0)?,
                amount: args.byte_or(vm, "amount", 255, 0)?,
            };
            server(vm, host, Permission::Entities)?.ask(op);
            Ok(PyVal::None)
        }
        "set_model" => {
            let model = args.text(vm, "model")?;
            let h = server(vm, host, Permission::Entities)?;
            ask_first(vm, h, "player_model_known", &[model.as_str().into()])?;
            h.ask(EngineOp::SetPlayerModel { slot, model });
            Ok(PyVal::None)
        }
        "reset_model" => {
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::ResetPlayerModel { slot });
            Ok(PyVal::None)
        }
        "set_angles" => {
            let angles = args.place(vm, "angles")?;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetAngles { index, angles });
            Ok(PyVal::None)
        }
        "set_origin" => {
            let origin = args.place(vm, "origin")?;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetOrigin { index, origin });
            Ok(PyVal::None)
        }
        "set_velocity" => {
            let velocity = args.place(vm, "velocity")?;
            let h = server(vm, host, Permission::Entities)?;
            h.ask(EngineOp::SetVelocity { index, velocity });
            Ok(PyVal::None)
        }
        "chat" | "say" => {
            let text = args.text(vm, "text")?;
            let h = server(vm, host, Permission::Messages)?;
            let slot = Some(slot);
            h.ask(EngineOp::SayText { slot, text });
            Ok(PyVal::None)
        }
        "print" | "console" => {
            let text = args.text(vm, "text")?;
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::PrintClient { slot, text });
            Ok(PyVal::None)
        }
        "center_print" => {
            let text = args.text(vm, "text")?;
            let h = server(vm, host, Permission::Messages)?;
            let slot = Some(slot);
            h.ask(EngineOp::CenterPrint { slot, text });
            Ok(PyVal::None)
        }
        "hud" => emit_hud_message(vm, Some(slot), &args, host),
        "dhud" => emit_dhud_message(vm, Some(slot), &args, host),
        "show_motd" => {
            let (title, body) = (args.text(vm, "title")?, args.text(vm, "body")?);
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::ShowMotd(ShowMotdSpec { slot, title, body }));
            Ok(PyVal::None)
        }
        "screen_fade" => emit_screen_fade(vm, Some(slot), &args, host),
        "screen_shake" => emit_screen_shake(vm, Some(slot), &args, host),
        "plain_hud" => {
            let channel = args.int_or(vm, "channel", 4)?;
            if !(1..=4).contains(&channel) {
                return Err(vm.runtime_err("ValueError", "channel must be 1 to 4"));
            }
            let spec = PlainHudSpec {
                slot,
                channel: channel as u8,
                x: args.float_or(vm, "x", -1.0)? as f32,
                y: args.float_or(vm, "y", 0.02)? as f32,
                rgb: args.rgb_or(vm, "rgb", [255, 176, 0])?,
                text: args.text(vm, "text")?,
            };
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::PlainHud(spec));
            Ok(PyVal::None)
        }
        "bar_time" => {
            let seconds = args.int(vm, "seconds")?.clamp(0, u16::MAX.into()) as u16;
            let h = server(vm, host, Permission::Messages)?;
            h.ask(EngineOp::BarTime(BarTimeSpec { slot, seconds }));
            Ok(PyVal::None)
        }
        "show_menu" => {
            let menu = match args.given("menu") {
                Some(PyVal::Handle(id)) => *id,
                other => {
                    let given = other.unwrap_or(&PyVal::None);
                    return Err(signature::not(vm, "show_menu(): menu", "a Menu", given));
                }
            };
            let page_and_time = page_and_time(vm, &args)?;
            show_menu_to_slot(vm, menu, slot, page_and_time, host)
        }
        "emit_sound" => {
            let h = server(vm, host, Permission::Sound)?;
            emit_sound(vm, index, &args, h)
        }
        "kick" => {
            let reason = args.text_or(vm, "reason", "");
            let h = server(vm, host, Permission::Commands)?;
            h.ask(EngineOp::Kick { slot, reason });
            Ok(PyVal::None)
        }
        "set_lang" => {
            let code = args.text(vm, "code")?;
            let Some(h) = host else {
                return Ok(PyVal::Bool(false));
            };
            let mut services = h.services.lock();
            let taken = services.lang.set_player_lang(slot, None, &code);
            Ok(PyVal::Bool(taken.is_some()))
        }
        _ => Err(vm.runtime_err(
            "AttributeError",
            format!("'Player' object has no attribute '{method}'"),
        )),
    }
}

fn translate_for_slot(
    vm: &PyVm,
    slot: Option<u8>,
    args: &Args<'_>,
    host: Option<&HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let key = args.text(vm, "key")?;
    let Some(h) = host else {
        return Ok(PyVal::Str(key));
    };
    let places = args.rest.iter().enumerate();
    let places = places.map(|(at, value)| (at.to_string(), vm.val_to_str(value)));
    let named = args.named.iter();
    let named = named.map(|(name, value)| (name.clone(), vm.val_to_str(value)));
    let given: Vec<(String, String)> = places.chain(named).collect();
    let given: Vec<_> = given
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let services = h.services.lock();
    Ok(PyVal::Str(services.lang.tr(slot, &key, &given)))
}

/// A time in seconds, never below 0.
fn seconds_or(vm: &PyVm, args: &Args<'_>, name: &str, usual: f64) -> Result<f32, PyError> {
    Ok(args.float_or(vm, name, usual)?.max(0.0) as f32)
}

fn emit_hud_message(
    vm: &PyVm,
    slot: Option<u8>,
    args: &Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let rgba1 = args.rgba_or(vm, "rgba", [255; 4])?;
    let spec = HudMessageSpec {
        slot,
        channel: args.int_or(vm, "channel", 1)?.clamp(0, 4) as u8,
        x: args.float_or(vm, "x", -1.0)? as f32,
        y: args.float_or(vm, "y", 0.35)? as f32,
        rgba1,
        rgba2: args.rgba_or(vm, "rgba2", rgba1)?,
        effect: args.byte_or(vm, "effect", 0, 0)?,
        fadein: seconds_or(vm, args, "fadein", 0.1)?,
        hold: seconds_or(vm, args, "hold", 2.0)?,
        fadeout: seconds_or(vm, args, "fadeout", 0.2)?,
        fxtime: seconds_or(vm, args, "fxtime", 0.0)?,
        text: args.text(vm, "text")?,
    };
    let h = server(vm, host, Permission::Messages)?;
    h.ask(EngineOp::HudMessage(spec));
    Ok(PyVal::None)
}

fn emit_dhud_message(
    vm: &PyVm,
    slot: Option<u8>,
    args: &Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let spec = DhudMessageSpec {
        slot,
        x: args.float_or(vm, "x", -1.0)? as f32,
        y: args.float_or(vm, "y", 0.25)? as f32,
        rgb: args.rgb_or(vm, "rgb", [255; 3])?,
        effect: args.byte_or(vm, "effect", 0, 0)?,
        fadein: seconds_or(vm, args, "fadein", 0.1)?,
        hold: seconds_or(vm, args, "hold", 2.0)?,
        fadeout: seconds_or(vm, args, "fadeout", 0.2)?,
        fxtime: seconds_or(vm, args, "fxtime", 0.0)?,
        text: args.text(vm, "text")?,
    };
    let h = server(vm, host, Permission::Messages)?;
    h.ask(EngineOp::DhudMessage(spec));
    Ok(PyVal::None)
}

fn emit_screen_fade(
    vm: &PyVm,
    slot: Option<u8>,
    args: &Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let spec = ScreenFadeSpec {
        slot,
        duration_sec: seconds_or(vm, args, "duration", 0.5)?,
        hold_sec: seconds_or(vm, args, "hold", 0.1)?,
        flags: args.int_or(vm, "flags", 0)?.clamp(0, u16::MAX.into()) as u16,
        rgba: args.rgba_or(vm, "rgba", [0, 0, 0, 128])?,
    };
    let h = server(vm, host, Permission::Messages)?;
    h.ask(EngineOp::ScreenFade(spec));
    Ok(PyVal::None)
}

fn emit_screen_shake(
    vm: &PyVm,
    slot: Option<u8>,
    args: &Args<'_>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let spec = ScreenShakeSpec {
        slot,
        amplitude: seconds_or(vm, args, "amplitude", 4.0)?,
        duration_sec: seconds_or(vm, args, "duration", 1.0)?,
        frequency: seconds_or(vm, args, "frequency", 32.0)?,
    };
    let h = server(vm, host, Permission::Messages)?;
    h.ask(EngineOp::ScreenShake(spec));
    Ok(PyVal::None)
}

/// Builds a [`PyEventObj`] for a dispatched hook invocation.
pub fn build_hook_event(
    vm: &mut PyVm,
    hook: HookId,
    phase: HookPhase,
    ev: &cs_mod_host::natives::ActiveEvent,
    snapshot: &EngineSnapshot,
) -> Result<ObjId, PyError> {
    let mut fields = BTreeMap::new();
    let mut single_player_slot = None;

    let make_player = |vm: &mut PyVm, raw: i32| -> Result<PyVal, PyError> {
        if let Ok(s) = u8::try_from(raw) {
            let id = vm.alloc(HeapObj::Native(NativeObjKind::Player(s)))?;
            Ok(PyVal::Handle(id))
        } else {
            Ok(PyVal::None)
        }
    };

    let make_entity = |vm: &mut PyVm, index: i32| -> Result<PyVal, PyError> {
        let entity = u16::try_from(index)
            .ok()
            .and_then(|i| snapshot.entities.get(&i));
        Ok(match entity.map(EntitySnap::handle) {
            Some(e) => PyVal::Handle(vm.alloc(HeapObj::Native(NativeObjKind::Entity(e)))?),
            None => PyVal::None,
        })
    };

    // What the game decides is not known in pre, unless a plugin before this one said it.
    let known_after = |value: i32| match phase {
        HookPhase::Pre => ev.new_i32.map_or(PyVal::None, |x| PyVal::Bool(x != 0)),
        HookPhase::Post => PyVal::Bool(value != 0),
    };

    match hook {
        HookId::PlayerSpawn
        | HookId::PlayerPostThink
        | HookId::PlayerJump
        | HookId::PlayerDuck
        | HookId::PlayerResetMaxSpeed
        | HookId::PlayerRespawn
        | HookId::ClientPutInServer
        | HookId::ClientDisconnect
        | HookId::ClientUserinfoChanged => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
                fields.insert("slot".to_string(), PyVal::Int(i64::from(s)));
                fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            }
        }
        HookId::ClientConnect => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
                fields.insert("slot".to_string(), PyVal::Int(i64::from(s)));
                fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            }
            fields.insert("name".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("address".to_string(), PyVal::Str(ev.str_args[1].clone()));
        }
        HookId::PlayerTakeDamage => {
            fields.insert("victim".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "victim_slot".to_string(),
                PyVal::Int(i64::from(ev.i32_args[0])),
            );
            fields.insert("attacker".to_string(), make_player(vm, ev.i32_args[1])?);
            fields.insert(
                "attacker_slot".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
            fields.insert(
                "hitgroup".to_string(),
                PyVal::Int(i64::from(ev.i32_args[2])),
            );
            fields.insert(
                "weapon_id".to_string(),
                PyVal::Int(i64::from(ev.i32_args[3])),
            );
            fields.insert(
                "damage_bits".to_string(),
                PyVal::Int(i64::from(ev.i32_args[4])),
            );
            fields.insert("team_attack".to_string(), PyVal::Bool(ev.i32_args[5] != 0));
            fields.insert(
                "damage".to_string(),
                PyVal::Float(f64::from(ev.f32_args[0])),
            );
        }
        HookId::PlayerKilled | HookId::PlayerDeath => {
            fields.insert("victim".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("killer".to_string(), make_player(vm, ev.i32_args[1])?);
            fields.insert("attacker".to_string(), make_player(vm, ev.i32_args[1])?);
            fields.insert(
                "weapon_id".to_string(),
                PyVal::Int(i64::from(ev.i32_args[2])),
            );
            fields.insert(
                "hitgroup".to_string(),
                PyVal::Int(i64::from(ev.i32_args[3])),
            );
            fields.insert("headshot".to_string(), PyVal::Bool(ev.i32_args[4] != 0));
            fields.insert("team_kill".to_string(), PyVal::Bool(ev.i32_args[5] != 0));
            fields.insert(
                "weapon_name".to_string(),
                PyVal::Str(ev.str_args[0].clone()),
            );
        }
        HookId::PlayerPreThink | HookId::RunUsercmd | HookId::PostUsercmd => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
            }
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("buttons".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            // Only the think of a player knows the buttons of the command before.
            let third = match hook {
                HookId::PlayerPreThink => "oldbuttons",
                _ => "msec",
            };
            fields.insert(third.to_string(), PyVal::Int(i64::from(ev.i32_args[2])));
            if hook == HookId::RunUsercmd {
                fields.insert("fields".to_string(), crate::live::fields(vm)?);
            }
        }
        HookId::PlayersShouldCollide => {
            fields.insert("slot_a".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("slot_b".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("player_a".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("player_b".to_string(), make_player(vm, ev.i32_args[1])?);
            fields.insert(
                "should_collide".to_string(),
                PyVal::Bool(ev.i32_args[2] != 0),
            );
        }
        HookId::CanBuyItem => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("item_id".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("price".to_string(), PyVal::Int(i64::from(ev.i32_args[2])));
        }
        HookId::CanHavePlayerItem
        | HookId::WeaponDeploy
        | HookId::WeaponPrimaryAttack
        | HookId::WeaponSecondaryAttack
        | HookId::WeaponReload
        | HookId::WeaponIdle
        | HookId::WeaponHolster
        | HookId::WeaponAnimation => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "weapon_id".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
            if hook == HookId::WeaponAnimation {
                fields.insert("anim".to_string(), PyVal::Int(i64::from(ev.i32_args[2])));
                fields.insert("predicted".to_string(), PyVal::Bool(ev.i32_args[3] != 0));
            }
        }
        HookId::PlayerTraceAttack => {
            let [damage, x, y, z] = ev.f32_args.map(|v| PyVal::Float(f64::from(v)));
            fields.insert("victim".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("attacker".to_string(), make_player(vm, ev.i32_args[1])?);
            for (at, name) in ["victim_slot", "attacker_slot", "hitgroup"]
                .iter()
                .enumerate()
            {
                fields.insert(name.to_string(), PyVal::Int(i64::from(ev.i32_args[at])));
            }
            fields.insert(
                "damage_bits".to_string(),
                PyVal::Int(i64::from(ev.i32_args[4])),
            );
            fields.insert("damage".to_string(), damage);
            fields.insert("direction".to_string(), PyVal::tuple(vec![x, y, z]));
        }
        HookId::BuyAttempt => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("item_id".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
        }
        HookId::PlayerBlind => {
            for (at, name) in [(0, "slot"), (1, "attacker_slot"), (2, "alpha")] {
                fields.insert(name.to_string(), PyVal::Int(ev.i32_args[at].into()));
            }
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("attacker".to_string(), make_player(vm, ev.i32_args[1])?);
            for (at, name) in [(0, "seconds"), (1, "hold")] {
                fields.insert(name.to_string(), PyVal::Float(ev.f32_args[at].into()));
            }
        }
        HookId::TeamChange => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "old_team".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
            fields.insert("team".to_string(), PyVal::Int(i64::from(ev.i32_args[2])));
        }
        HookId::SpawnPoint => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("team".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            let spot = match ev.new_i32 {
                Some(index) => make_entity(vm, index)?,
                None => PyVal::None,
            };
            fields.insert("spot".to_string(), spot);
        }
        HookId::RoundEndCheck => {}
        HookId::EntityUse => {
            fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            fields.insert("activator".to_string(), make_entity(vm, ev.i32_args[1])?);
            fields.insert("caller".to_string(), make_entity(vm, ev.i32_args[2])?);
            fields.insert("use_type".to_string(), PyVal::Int(ev.i32_args[3].into()));
            fields.insert("value".to_string(), PyVal::Float(ev.f32_args[0].into()));
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
            // A player is between 1 and 32.
            let player = Some(ev.i32_args[1] - 1).filter(|slot| (0..32).contains(slot));
            fields.insert("player".to_string(), make_player(vm, player.unwrap_or(-1))?);
        }
        HookId::SetModel => {
            fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("model".to_string(), PyVal::Str(ev.str_args[1].clone()));
        }
        HookId::EntitySound => {
            fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("sample".to_string(), PyVal::Str(ev.str_args[1].clone()));
            for (at, name) in [(1, "channel"), (2, "pitch"), (3, "flags")] {
                fields.insert(name.to_string(), PyVal::Int(ev.i32_args[at].into()));
            }
            for (at, name) in [(0, "volume"), (1, "attenuation")] {
                fields.insert(name.to_string(), PyVal::Float(ev.f32_args[at].into()));
            }
        }
        HookId::LogEvent => {
            let parts = LiveValue::decode_all(&ev.payload).and_then(|mut all| all.pop());
            let parts = crate::live::from_live(vm, parts.unwrap_or_default())?;
            fields.insert("line".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("parts".to_string(), parts);
        }
        HookId::MapKeyValues => {
            let keys = LiveValue::decode_all(&ev.payload).and_then(|mut all| all.pop());
            let keys = crate::live::map::keys_to_dict(vm, keys.unwrap_or_default())?;
            fields.insert("ent_index".to_string(), PyVal::Int(ev.i32_args[0].into()));
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("keys".to_string(), keys);
        }
        HookId::UserMessage => {
            let slot = ev.i32_args[0];
            let [x, y, z, _] = ev.f32_args;
            let place = (ev.i32_args[1] != 0).then(|| py_vec3([x, y, z]));
            let values = LiveValue::decode_all(&ev.payload).and_then(|mut all| all.pop());
            let values = crate::live::from_live(vm, values.unwrap_or_default())?;
            fields.insert("name".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("slot".to_string(), PyVal::Int(slot.into()));
            let player = match slot {
                0.. => make_player(vm, slot)?,
                _ => PyVal::None,
            };
            fields.insert("player".to_string(), player);
            fields.insert("place".to_string(), place.unwrap_or(PyVal::None));
            fields.insert("values".to_string(), values);
        }
        HookId::WeaponBoxDropped => {
            fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[1])?);
            fields.insert(
                "weapon_id".to_string(),
                PyVal::Int(i64::from(ev.i32_args[2])),
            );
        }
        HookId::EntityTakeDamage => {
            for (at, name) in ["entity", "inflictor", "attacker"].into_iter().enumerate() {
                let entity = match ev.i32_args[at] {
                    0 => PyVal::None,
                    index => make_entity(vm, index)?,
                };
                fields.insert(name.to_string(), entity);
            }
            let bits = PyVal::Int(i64::from(ev.i32_args[3]));
            fields.insert("damage_bits".to_string(), bits);
            fields.insert("takes_damage".to_string(), PyVal::Bool(ev.i32_args[4] != 0));
            let damage = PyVal::Float(f64::from(ev.f32_args[0]));
            fields.insert("damage".to_string(), damage);
        }
        HookId::Bullet => {
            fields.insert("shooter".to_string(), make_entity(vm, ev.i32_args[0])?);
            let hit = match ev.i32_args[1] {
                0 => PyVal::None,
                index => make_entity(vm, index)?,
            };
            fields.insert("entity".to_string(), hit);
            for (at, name) in [(2, "weapon_id"), (3, "hitgroup")] {
                let value = PyVal::Int(i64::from(ev.i32_args[at]));
                fields.insert(name.to_string(), value);
            }
            let number = |at| ev.f32_arg(at).unwrap_or(0.0);
            fields.insert("damage".to_string(), PyVal::Float(f64::from(number(0))));
            for (at, name) in [(1, "start"), (4, "end"), (7, "normal")] {
                let place = py_vec3([number(at), number(at + 1), number(at + 2)]);
                fields.insert(name.to_string(), place);
            }
        }
        HookId::ClientAuthorized => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("authid".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
        HookId::ClientCvarValue => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("request".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("cvar".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("value".to_string(), PyVal::Str(ev.str_args[1].clone()));
        }
        HookId::CvarChanged => {
            fields.insert("cvar".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("old".to_string(), PyVal::Str(ev.str_args[1].clone()));
            fields.insert("new".to_string(), PyVal::Str(ev.str_args[2].clone()));
        }
        HookId::PlayerSay => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("team_only".to_string(), PyVal::Bool(ev.i32_args[1] != 0));
            fields.insert("message".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
        HookId::MenuSelect => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("menu_id".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert(
                "item_index".to_string(),
                PyVal::Int(i64::from(ev.i32_args[2])),
            );
            fields.insert("info".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
        HookId::RoundStart => {
            fields.insert(
                "round_num".to_string(),
                PyVal::Int(i64::from(ev.i32_args[0])),
            );
        }
        HookId::RoundEnd => {
            fields.insert("winner".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("reason".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("bonus".to_string(), PyVal::Int(i64::from(ev.i32_args[2])));
        }
        HookId::BombPlanting
        | HookId::BombPlanted
        | HookId::BombDefusing
        | HookId::BombDefused
        | HookId::BombExploded => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("has_kit".to_string(), PyVal::Bool(ev.i32_args[1] != 0));
            fields.insert(
                "origin".to_string(),
                PyVal::tuple(vec![
                    PyVal::Float(f64::from(ev.f32_args[0])),
                    PyVal::Float(f64::from(ev.f32_args[1])),
                    PyVal::Float(f64::from(ev.f32_args[2])),
                ]),
            );
        }
        HookId::HostageTouched | HookId::HostageRescued => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "ent_index".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
        }
        HookId::GrenadeThrow => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "weapon_id".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
            // In pre there is no grenade yet.
            let thrown = match ev.i32_args[2] {
                index @ 1.. => PyVal::Int(index.into()),
                _ => PyVal::None,
            };
            fields.insert("ent_index".to_string(), thrown);
        }
        HookId::ClientCommand => {
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("command".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("arg1".to_string(), PyVal::Str(ev.str_args[1].clone()));
            fields.insert("args".to_string(), PyVal::Str(ev.str_args[2].clone()));
        }
        HookId::ServerCommand => {
            fields.insert("command".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("arg1".to_string(), PyVal::Str(ev.str_args[1].clone()));
            fields.insert("args".to_string(), PyVal::Str(ev.str_args[2].clone()));
        }
        HookId::StartFrame => {
            fields.insert(
                "frametime".to_string(),
                PyVal::Float(f64::from(ev.f32_args[0])),
            );
        }
        HookId::ServerActivate => {
            fields.insert(
                "max_clients".to_string(),
                PyVal::Int(i64::from(ev.i32_args[0])),
            );
            fields.insert("map_name".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
        HookId::SpawnEntity => {
            fields.insert(
                "ent_index".to_string(),
                PyVal::Int(i64::from(ev.i32_args[0])),
            );
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
        HookId::Touch | HookId::Blocked => {
            fields.insert("ent_a".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("ent_b".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            fields.insert("other".to_string(), make_entity(vm, ev.i32_args[1])?);
        }
        HookId::UpdateClientData => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
            }
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("send_weapons".to_string(), PyVal::Bool(ev.i32_args[1] != 0));
            // Before the game worked them out there is only what a plugin wrote.
            let (viewmodel, fov) = match phase {
                HookPhase::Pre => (ev.new_i32, ev.new_f32),
                HookPhase::Post => (Some(ev.i32_args[2]), Some(ev.f32_args[0])),
            };
            let viewmodel = viewmodel.map_or(PyVal::None, |x| PyVal::Int(x.into()));
            fields.insert("viewmodel".to_string(), viewmodel);
            let fov = fov.map_or(PyVal::None, |x| PyVal::Float(x.into()));
            fields.insert("fov".to_string(), fov);
            fields.insert("fields".to_string(), crate::live::fields(vm)?);
        }
        HookId::GetWeaponData => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
            }
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert("send_weapons".to_string(), PyVal::Bool(ev.i32_args[1] != 0));
            fields.insert("has_data".to_string(), known_after(ev.i32_args[2]));
        }
        HookId::AddToFullPack => {
            if let Ok(s) = u8::try_from(ev.i32_args[0]) {
                single_player_slot = Some(s);
            }
            fields.insert("slot".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("viewer".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("player".to_string(), make_player(vm, ev.i32_args[0])?);
            fields.insert(
                "ent_index".to_string(),
                PyVal::Int(i64::from(ev.i32_args[1])),
            );
            fields.insert(
                "hostflags".to_string(),
                PyVal::Int(i64::from(ev.i32_args[2])),
            );
            fields.insert(
                "send_weapons".to_string(),
                PyVal::Bool((ev.i32_args[2] & 1) != 0),
            );
            fields.insert("in_pvs".to_string(), PyVal::Bool(ev.i32_args[3] != 0));
            fields.insert("is_self".to_string(), PyVal::Bool(ev.i32_args[4] != 0));
            fields.insert("included".to_string(), known_after(ev.i32_args[5]));
            fields.insert("classname".to_string(), PyVal::Str(ev.str_args[0].clone()));
            fields.insert("fields".to_string(), crate::live::fields(vm)?);
        }
        _ => {
            if hook == HookId::Think {
                fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
            }
            if hook == HookId::EngEmitSound {
                fields.insert("entity".to_string(), make_entity(vm, ev.i32_args[0])?);
                fields.insert("sample".to_string(), PyVal::Str(ev.str_args[0].clone()));
                fields.insert("channel".to_string(), PyVal::Int(ev.i32_args[1].into()));
                fields.insert("pitch".to_string(), PyVal::Int(ev.i32_args[2].into()));
                fields.insert("volume".to_string(), PyVal::Float(ev.f32_args[0].into()));
                let attenuation = PyVal::Float(ev.f32_args[1].into());
                fields.insert("attenuation".to_string(), attenuation);
            }
            if hook == HookId::Rewound {
                fields.insert("seconds".to_string(), PyVal::Float(ev.f32_args[0].into()));
            }
            fields.insert("arg0".to_string(), PyVal::Int(i64::from(ev.i32_args[0])));
            fields.insert("arg1".to_string(), PyVal::Int(i64::from(ev.i32_args[1])));
            fields.insert("str0".to_string(), PyVal::Str(ev.str_args[0].clone()));
        }
    }

    vm.alloc(HeapObj::Native(NativeObjKind::Event(PyEventObj {
        hook,
        phase,
        fields,
        single_player_slot,
        new_int: None,
        new_float: None,
        new_text: None,
    })))
}

pub(crate) fn require_perm(
    vm: &PyVm,
    host: &HostBridge<'_>,
    perm: Permission,
) -> Result<(), PyError> {
    match host.has_perm(perm) {
        true => Ok(()),
        false => Err(missing_perm(vm, perm)),
    }
}

fn missing_perm(vm: &PyVm, perm: Permission) -> PyError {
    let why = format!("missing required permission '{}'", perm.as_str());
    vm.runtime_err("PermissionError", why)
}

/// `emit_sound(..., channel=0, volume=1.0, attenuation=0.8, pitch=100)` of an entity.
fn emit_sound(
    vm: &mut PyVm,
    ent_index: u16,
    args: &Args<'_>,
    h: &mut HostBridge<'_>,
) -> Result<PyVal, PyError> {
    let number = |name: &str, usual: f64, least: f64, most: f64| {
        Ok(args.float_or(vm, name, usual)?.clamp(least, most))
    };
    let op = EngineOp::EmitSound {
        ent_index,
        sample: args.text(vm, "sample")?,
        channel: number("channel", 0.0, 0.0, 255.0)? as u8,
        volume: number("volume", 1.0, 0.0, 1.0)? as f32,
        attenuation: number("attenuation", SOUND_ATTENUATION.into(), 0.0, 4.0)? as f32,
        pitch: number("pitch", SOUND_PITCH.into(), 1.0, 255.0)? as u8,
    };
    let sample = args.text(vm, "sample")?;
    ask_first(vm, h, "sound_known", &[LiveValue::Text(sample)])?;
    h.ask(op);
    Ok(PyVal::None)
}

/// The call that says which names a hook is for, with its first arguments.
fn only_call(hook: HookId) -> Option<(&'static str, Vec<LiveValue>)> {
    match hook {
        HookId::UserMessage => Some(("message_only", Vec::new())),
        HookId::AddToFullPack
        | HookId::EntitySound
        | HookId::EntityUse
        | HookId::MapKeyValues
        | HookId::SetModel
        | HookId::SpawnEntity
        | HookId::Think
        | HookId::Touch => Some(("class_only", vec![hook.as_name().into()])),
        _ => None,
    }
}

/// The names of `only=` for hooks about entities are those of classes: a path would never be one.
fn check_only(vm: &PyVm, hook: HookId, only: &[String]) -> Result<(), PyError> {
    if !matches!(only_call(hook), Some(("class_only", _))) {
        return Ok(());
    }
    let Some(path) = only.iter().find(|name| name.contains(['/', '.', '*'])) else {
        return Ok(());
    };
    let hint = match hook {
        HookId::EntitySound => "; compare a sound with ev.sample in the function",
        _ => "",
    };
    let why = format!(
        "`only` of the hook '{}' takes classes of entities, such as \"player\", not '{path}'{hint}",
        hook.as_name()
    );
    Err(vm.runtime_err("ValueError", why))
}

fn parse_hook_id(vm: &PyVm, val: &PyVal) -> Result<HookId, PyError> {
    match val {
        PyVal::Int(n) => HookId::from_i32(*n as i32)
            .ok_or_else(|| vm.runtime_err("ValueError", format!("unknown HookId {n}"))),
        PyVal::Str(s) => HookId::from_name(s)
            .ok_or_else(|| vm.runtime_err("ValueError", format!("unknown hook name '{s}'"))),
        _ => Err(vm.runtime_err("TypeError", "hook must be HookId int or hook name str")),
    }
}

fn parse_hook_phase(vm: &PyVm, val: &PyVal) -> Result<HookPhase, PyError> {
    match val {
        PyVal::Int(n) => HookPhase::from_i32(*n as i32)
            .ok_or_else(|| vm.runtime_err("ValueError", format!("invalid HookPhase {n}"))),
        PyVal::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
            "pre" => Ok(HookPhase::Pre),
            "post" => Ok(HookPhase::Post),
            _ => Err(vm.runtime_err(
                "ValueError",
                format!("the phase of a hook is \"pre\" or \"post\", not `{s}`"),
            )),
        },
        _ => Err(vm.runtime_err("TypeError", "phase must be 'pre', 'post', or HookPhase")),
    }
}

fn default_phase_for_hook(hook: HookId) -> HookPhase {
    match hook {
        HookId::PlayerSpawn
        | HookId::PlayerKilled
        | HookId::PlayerDeath
        | HookId::RoundStart
        | HookId::RoundEnd
        | HookId::FreezeTimeEnd
        | HookId::PlayerPostThink
        | HookId::ClientPutInServer
        | HookId::ClientDisconnect
        | HookId::BombPlanted
        | HookId::BombDefused
        | HookId::BombExploded
        | HookId::HostageRescued
        | HookId::GrenadeThrow => HookPhase::Post,
        // Those that are only told of afterwards.
        _ if !hook.is_called(HookPhase::Pre) => HookPhase::Post,
        _ => HookPhase::Pre,
    }
}

pub(crate) fn py_vec3(v: [f32; 3]) -> PyVal {
    PyVal::tuple(v.map(|c| PyVal::Float(f64::from(c))))
}

pub(crate) fn py_of_rpc(value: RpcValue) -> PyVal {
    match value {
        RpcValue::Int(n) => PyVal::Int(n.into()),
        RpcValue::Float(f) => PyVal::Float(f.into()),
        RpcValue::Str(s) => PyVal::Str(s),
        RpcValue::Bytes(b) => PyVal::Str(String::from_utf8_lossy(&b).into_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::signature::{LEADERBOARD, MENU, MOD, PLAYER, STORAGE, VFX};

    /// The names `call_<kind>_method` answers to, read from this file.
    fn answered(kind: &str) -> BTreeSet<&'static str> {
        let source = include_str!("bindings.rs");
        let head = format!("\nfn call_{kind}_method(");
        let from = source.find(&head).expect("the function");
        let body = &source[from + 1..];
        let body = &body[..body.find("\n}").expect("its end")];
        body.lines()
            .filter(|l| l.starts_with("        \""))
            .filter_map(|l| l.split_once(" =>"))
            .flat_map(|(names, _)| names.split('|'))
            .map(|n| n.trim().trim_matches('"'))
            .collect()
    }

    #[test]
    fn every_method_can_be_read_and_every_name_be_called() {
        for (kind, known) in [
            ("mod", MOD),
            ("vfx", VFX),
            ("storage", STORAGE),
            ("leaderboard", LEADERBOARD),
            ("menu", MENU),
            ("player", PLAYER),
        ] {
            let known: BTreeSet<_> = known.iter().map(|(name, _)| *name).collect();
            assert_eq!(answered(kind), known, "{kind}");
        }
    }
}
