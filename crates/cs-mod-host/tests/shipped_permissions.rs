//! The manifest of every shipped package lists what its module needs.

use std::path::{Path, PathBuf};

use cs_mod_api::{HOST_MODULE, ModManifest, Permission};
use cs_mod_host::runtime::permissions_of;
use wasmi::{Engine, Module};

/// Functions a module asks for and never calls, each with the reason.
const NEVER_CALLED: &[(&str, &str)] = &[];

/// The folders with a `mod.toml` and a `server.wasm`.
fn packages(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && !path.ends_with("target") {
            packages(&path, found);
        }
    }
    if folder.join("server.wasm").is_file() {
        found.push(folder.to_path_buf());
    }
}

/// The functions of the host the module can call.
fn functions(package: &Path) -> Vec<String> {
    let wasm = std::fs::read(package.join("server.wasm")).unwrap();
    let module = Module::new(&Engine::default(), &wasm[..]).unwrap();
    let imports = module.imports().filter(|i| i.module() == HOST_MODULE);
    imports.map(|i| i.name().to_string()).collect()
}

#[test]
fn every_shipped_package_lists_the_permissions_it_needs() {
    let mut all = Vec::new();
    packages(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods"),
        &mut all,
    );
    assert!(all.len() >= 10, "{all:?}");
    let mut missing = Vec::new();
    for package in all {
        let text = std::fs::read_to_string(package.join("mod.toml")).unwrap();
        let manifest = ModManifest::parse_toml(&text).unwrap();
        let name = manifest.id.as_str();
        for function in functions(&package) {
            for needs in permissions_of(&function) {
                let known = NEVER_CALLED.contains(&(name, function.as_str()));
                if !manifest.permissions.contains(*needs) && !known {
                    missing.push(format!("{name}: `{function}` needs {needs:?}"));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

/// The list of what each function needs is as the functions themselves ask.
#[test]
fn the_list_of_permissions_is_as_the_functions_ask() {
    let source = include_str!("../src/runtime.rs");
    let mut functions = 0;
    for part in source.split("linker.func_wrap(").skip(1) {
        let mut words = part.split('"');
        if !words.next().unwrap().contains("HOST_MODULE") {
            continue;
        }
        let name = words.next().unwrap();
        let mut asks: Vec<&str> = part
            .split("has_perm(Permission::")
            .skip(1)
            .map(|rest| rest.split(')').next().unwrap())
            .collect();
        if part.contains(".want_file(") {
            asks.push("Entities");
        }
        asks.sort_unstable();
        asks.dedup();
        let name_of = |p: &Permission| format!("{p:?}");
        let mut listed: Vec<String> = permissions_of(name).iter().map(name_of).collect();
        listed.sort_unstable();
        assert_eq!(listed, asks, "{name}");
        functions += 1;
    }
    assert!(functions > 100, "{functions}");
}
