//! The interpreter of the plugins jumps from one instruction to the next without growing the stack
//! only when the compiler makes tail calls of the jumps. In a release build it does that when the
//! interpreter is one unit (`[profile.release.package.wasmi]` in Cargo.toml); if it does not, this
//! test ends the whole test program with a stack overflow:
//!
//! `cargo test --release -p cs-mod-host --test long_loop`

use std::collections::BTreeMap;

use cs_cvar::CVarRegistry;
use cs_engine::{Server, ServerConfig, ServerMap};
use cs_game::CsGame;
use cs_mod_api::ModManifest;
use cs_mod_host::{LoadedPackage, ModStatus, ModdedGame, ServerModHost, compile_wat_to_wasm};
use cs_proto48::delta::DeltaRegistry;
use cs_transport::LoopbackHub;

/// Moves numbers about in its memory, 50,000 times in each frame.
const PLUGIN: &str = r#"
(module
    (import "cs16_mod" "hook_register" (func $register (param i32 i32 i32) (result i32)))
    (memory (export "memory") 1)
    (func (export "cs_mod_init") (result i32)
        (drop (call $register (i32.const 11) (i32.const 0) (i32.const 0)))
        (i32.const 0))
    (func (export "cs_mod_hook") (param i32 i32) (result i32)
        (local $i i32) (local $at i32) (local $sum f32)
        (loop $again
            (local.set $at (i32.and (i32.mul (local.get $i) (i32.const 28)) (i32.const 0xfffc)))
            (local.set $sum
                (f32.add
                    (f32.mul (local.get $sum) (f32.const 0.5))
                    (f32.load (local.get $at))))
            (if (f32.gt (local.get $sum) (f32.const 100))
                (then (local.set $sum (f32.const 1))))
            (f32.store (local.get $at) (f32.add (local.get $sum) (f32.const 1)))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br_if $again (i32.lt_u (local.get $i) (i32.const 50000))))
        (i32.const 0)))
"#;

#[test]
fn a_long_loop_of_a_plugin_does_not_fill_the_stack() {
    let manifest = "id = \"long_loop\"\nversion = \"1.0.0\"\napi_version = 2\npermissions = []\n\
                    fuel_per_frame = 10000000\n";
    let mut host = ServerModHost::new();
    host.load_package(LoadedPackage {
        manifest: ModManifest::parse_toml(manifest).unwrap(),
        source_path: None,
        server_wasm: Some(compile_wat_to_wasm(PLUGIN).unwrap()),
        client_wasm: None,
        client_bundle: None,
        assets: BTreeMap::new(),
    })
    .unwrap();
    let mut server = Server::new(
        ServerConfig::default(),
        ServerMap::stub_with_entities("de_dust2", Vec::new()),
        ModdedGame::new(CsGame::new(), host),
        DeltaRegistry::cs16_default(),
        CVarRegistry::new_with_defaults(),
    );
    let mut hub = LoopbackHub::new();
    for frame in 1..=4 {
        server.frame(&mut hub, f64::from(frame) * 0.01);
    }
    let plugin = &server.game().host.list_mods()[0];
    assert_eq!(plugin.status, ModStatus::Active);
    let used = server.game().host.resmon_snapshot();
    assert!(used[0].fuel_used > 2_000_000, "the loop ran: {used:?}");
}
