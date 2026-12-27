//! Plugins in Rust and Go, built from `tests/fixtures`.

use std::path::{Path, PathBuf};
use std::process::Command;

use cs_mod_api::ModManifest;
use cs_mod_host::{LoadedPackage, ServerModHost};

use super::host_with;

fn fixture(name: &str) -> PathBuf {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    tests.join("fixtures").join(name)
}

fn built(command: &mut Command, wasm: &Path) -> Vec<u8> {
    let out = command.output().expect("the compiler starts");
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    std::fs::read(wasm).unwrap()
}

pub fn rust_plugin(name: &str) -> Vec<u8> {
    let dir = fixture(name);
    let wasm = module(&dir, name, "dev");
    let _ = std::fs::remove_file(dir.join("Cargo.lock"));
    wasm
}

/// The module `name` in the folder `dir`, built with a profile of its own `Cargo.toml`.
pub fn module(dir: &Path, name: &str, profile: &str) -> Vec<u8> {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    // The versions of the game's own list: one that was withdrawn since would be refused without.
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    if !dir.join("Cargo.lock").exists() {
        std::fs::copy(list, dir.join("Cargo.lock")).expect("the list of versions");
    }
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["build", "--lib", "--offline", "--jobs", "2", "--target"]);
    cargo.args(["wasm32-unknown-unknown", "--profile", profile]);
    cargo.arg("--target-dir").arg(target).current_dir(dir);
    let out = if profile == "dev" { "debug" } else { profile };
    built(
        &mut cargo,
        &target.join(format!("wasm32-unknown-unknown/{out}/{name}.wasm")),
    )
}

pub fn go_plugin(name: &str) -> Vec<u8> {
    let wasm = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.wasm"));
    let mut go = Command::new("go");
    go.args(["build", "-buildmode=c-shared", "-o"]).arg(&wasm);
    go.arg(".").current_dir(fixture(name));
    go.envs([("GOOS", "wasip1"), ("GOARCH", "wasm"), ("GOPROXY", "off")]);
    built(&mut go, &wasm)
}

/// `permissions` as in a manifest: `"entities", "timers"`.
pub fn host_with_wasm(id: &str, permissions: &str, wasm: Vec<u8>) -> ServerModHost {
    let manifest = format!(
        "id = \"{id}\"\nversion = \"1.0.0\"\napi_version = 2\npermissions = [{permissions}]\n\
         fuel_per_frame = 10000000\nmax_memory_bytes = 16777216\n"
    );
    let mut host = host_with(&[]);
    host.load_package(LoadedPackage {
        manifest: ModManifest::parse_toml(&manifest).unwrap(),
        source_path: None,
        server_wasm: Some(wasm),
        client_wasm: None,
        client_bundle: None,
        assets: Default::default(),
    })
    .unwrap();
    host
}
