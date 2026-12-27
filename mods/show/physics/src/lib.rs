//! Boxes and barrels that fall, tumble, pile up and fly, for all plugins: see `calls`.

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use cs_mod_sdk::{Cvar, HookAction, HookId, HookPhase, HostBridge, LiveValue};
use glam::Vec3;

use calls::Limits;
use world::World;

pub mod angles;
pub mod body;
pub mod calls;
pub mod ground;
pub mod shape;
pub mod sim;
pub mod solver;
pub mod taken;
pub mod world;

cs_mod_sdk::cs16_wasm_host_bridge!();

static WORLD: LazyLock<Mutex<World>> = LazyLock::new(Mutex::default);

const BLAST: i32 = 1 << 6 | 1 << 24;

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Name, value, the most it may be, and what it is for.
const CVARS: [(&str, &str, f32, &str); 4] = [
    ("physics_max", "120", 200.0, "How many bodies there may be"),
    (
        "physics_hurt",
        "300",
        5000.0,
        "How fast a body must be to hurt a player; 0: never",
    ),
    (
        "physics_blast",
        "1",
        10.0,
        "How strong grenades push bodies",
    ),
    (
        "physics_keep",
        "0",
        1.0,
        "1: bodies stay when a round starts",
    ),
];

const HOOKS: [(HookId, HookPhase); 6] = [
    (HookId::StartFrame, HookPhase::Pre),
    (HookId::RoundStart, HookPhase::Post),
    (HookId::ServerDeactivate, HookPhase::Post),
    (HookId::Bullet, HookPhase::Pre),
    (HookId::EntityTakeDamage, HookPhase::Pre),
    (HookId::Rewound, HookPhase::Post),
];

pub fn init(host: &mut impl HostBridge) -> i32 {
    for file in calls::files() {
        host.precache_model(&file);
    }
    for kind in ["wood", "metal"] {
        for n in 1..=3 {
            host.precache_sound(&format!("debris/{kind}{n}.wav"));
        }
    }
    for (name, value, most, help) in CVARS {
        if let Err(why) = Cvar::register(host, name, value, help, 0, Some(0.0), Some(most)) {
            host.print_all(&format!("[physics] {why}\n"));
        }
    }
    calls::export(host);
    for (hook, phase) in HOOKS {
        // Not every server goes back in time.
        if hook.is_called(phase) {
            host.hook_register(hook, phase, 0);
        }
    }
    0
}

pub fn on_frame(host: &mut impl HostBridge) -> HookAction {
    let frametime = host.hook_arg_f32(0);
    world().frame(host, frametime);
    HookAction::Continue
}

pub fn on_round(host: &mut impl HostBridge) -> HookAction {
    if host.cvar_get_f32("physics_keep") == 0.0 {
        world().clear();
    }
    HookAction::Continue
}

/// The entities go with the map.
pub fn on_map_end(_: &mut impl HostBridge) -> HookAction {
    *world() = World::new();
    HookAction::Continue
}

pub fn on_bullet(host: &mut impl HostBridge) -> HookAction {
    let mut world = world();
    let (shooter, hit) = (host.hook_arg_i32(0), host.hook_arg_i32(1));
    if world.count() > 0 && (1..=32).contains(&shooter) {
        let place = |at: i32| {
            let [x, y, z] = [0, 1, 2].map(|n| host.hook_arg_f32(at + n));
            Vec3::new(x, y, z)
        };
        let (damage, start, end) = (host.hook_arg_f32(0), place(1), place(4));
        world.shot(shooter as u8 - 1, hit as u16, damage, start, end);
    }
    HookAction::Continue
}

/// A grenade tells of each entity it reaches. The first of our bodies is enough.
pub fn on_damage(host: &mut impl HostBridge) -> HookAction {
    let mut world = world();
    let [entity, by_what, attacker, bits] = [0, 1, 2, 3].map(|n| host.hook_arg_i32(n));
    if bits & BLAST == 0 || world.body_of(entity as u16) == 0 || !world.new_blast(by_what) {
        return HookAction::Continue;
    }
    if let Some(at) = host.ent_get_origin(by_what as u16) {
        let strong = host.cvar_get_f32("physics_blast");
        let by = (1..=32).contains(&attacker).then(|| (attacker - 1) as u8);
        world.blast(at.into(), by, 900.0 * strong, 350.0);
    }
    HookAction::Continue
}

pub fn on_rewound(host: &mut impl HostBridge) -> HookAction {
    world().go_back(host);
    HookAction::Continue
}

pub fn on_call(host: &mut impl HostBridge, id: i32) -> i32 {
    let args = LiveValue::decode_all(&host.hook_arg_bytes()).unwrap_or_default();
    let limits = Limits {
        bodies: host.cvar_get_f32("physics_max") as usize,
    };
    calls::answer(&mut world(), id, args, &limits)
}

cs_mod_sdk::cs16_wasm_exports! {
    init: init,
    hooks: [
        (HookId::StartFrame, HookPhase::Pre) => on_frame,
        (HookId::RoundStart, HookPhase::Post) => on_round,
        (HookId::ServerDeactivate, HookPhase::Post) => on_map_end,
        (HookId::Bullet, HookPhase::Pre) => on_bullet,
        (HookId::EntityTakeDamage, HookPhase::Pre) => on_damage,
        (HookId::Rewound, HookPhase::Post) => on_rewound,
    ],
    rpc: on_call,
}
