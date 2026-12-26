//! The C and C++ headers and every plugin in C++ are read by a real compiler, and the numbers in the
//! headers and in Go are those of the server. No module is built: that needs clang for WASM.
//!
//! The compiler is `CXX`, else Visual Studio's on Windows and `c++` elsewhere. Without one the test
//! says so and is done.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every C++ file outside of the headers.
fn sources() -> Vec<PathBuf> {
    let fixtures = root().join("crates/cs-mod-py/tests/fixtures");
    let mut found = vec![
        fixtures.join("bots_cpp.cpp"),
        fixtures.join("control_cpp.cpp"),
        fixtures.join("live_cpp.cpp"),
        fixtures.join("classes_cpp.cpp"),
        fixtures.join("past_cpp.cpp"),
    ];
    for kind in ["std", "gamemodes", "community"] {
        for entry in std::fs::read_dir(root().join("mods").join(kind)).unwrap() {
            found.push(entry.unwrap().path().join("main.cpp"));
        }
    }
    found.retain(|p| p.is_file());
    found
}

/// Runs the compiler for its messages only; `None` without a compiler.
fn check(file: &Path) -> Option<Result<(), String>> {
    let is_c = file.extension().is_some_and(|e| e == "h");
    let mut command = match std::env::var_os("CXX") {
        Some(own) => Command::new(own),
        None if cfg!(windows) => return visual_studio(file, is_c),
        None => Command::new("c++"),
    };
    let language = if is_c {
        ["-xc", "-std=c99"]
    } else {
        ["-xc++", "-std=c++20"]
    };
    command
        .args(language)
        .args(["-fsyntax-only", "-Wall", "-I"])
        .arg(root().join("sdk/cpp"))
        .arg(file);
    said(command)
}

#[cfg(windows)]
fn visual_studio(file: &Path, is_c: bool) -> Option<Result<(), String>> {
    use std::os::windows::process::CommandExt;
    let programs = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?);
    let found = Command::new(programs.join("Microsoft Visual Studio/Installer/vswhere.exe"))
        .args(["-latest", "-products", "*", "-property", "installationPath"])
        .output()
        .ok()?;
    let studio = String::from_utf8(found.stdout).ok()?;
    let setup = Path::new(studio.trim()).join(r"VC\Auxiliary\Build\vcvars64.bat");
    if studio.trim().is_empty() || !setup.is_file() {
        return None;
    }
    let language = if is_c {
        "/TC /std:c11"
    } else {
        "/TP /std:c++20"
    };
    let mut command = Command::new("cmd");
    command.raw_arg(format!(
        r#"/d /s /c ""{}" >nul 2>nul && cl /nologo {language} /Zs /EHsc /W3 /I "{}" "{}"""#,
        setup.display(),
        root().join(r"sdk\cpp").display(),
        file.display(),
    ));
    said(command)
}

#[cfg(not(windows))]
fn visual_studio(_: &Path, _: bool) -> Option<Result<(), String>> {
    None
}

fn said(mut command: Command) -> Option<Result<(), String>> {
    let out = command.output().ok()?;
    let text = [out.stdout, out.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    Some(if out.status.success() {
        Ok(())
    } else {
        Err(text)
    })
}

#[test]
fn a_compiler_reads_the_headers_and_the_plugins() {
    let mut files = sources();
    files.push(root().join("sdk/cpp/cs16_mod.h"));
    files.push(root().join("sdk/cpp/live.hpp"));
    assert!(files.len() >= 5, "{files:?}");
    let mut wrong = String::new();
    for file in files {
        match check(&file) {
            None => {
                eprintln!("skipped: no C++ compiler");
                return;
            }
            Some(Ok(())) => {}
            Some(Err(text)) => wrong += &text,
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn every_language_has_the_numbers_of_the_hooks() {
    let words = |path: &str| {
        let text = std::fs::read_to_string(root().join(path)).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let c = words("sdk/cpp/cs16_mod.h");
    let cpp = words("sdk/cpp/cs16_mod.hpp");
    let go = words("sdk/go/cs16mod/hooks.go");
    let python = words("sdk/python/cs16.pyi");
    let mut missing = Vec::new();
    for hook in cs_mod_api::HookId::ALL {
        let number = *hook as u32;
        let upper = hook.as_name().to_ascii_uppercase();
        for (text, wanted) in [
            (&c, format!("CS16_HOOK_{upper} = {number}")),
            (&cpp, format!("{hook:?} = CS16_HOOK_{upper}")),
            (&go, format!("Hook{hook:?} HookID = {number} ")),
            (&python, format!("{upper}: int = {number} ")),
        ] {
            if !text.contains(&wanted) {
                missing.push(wanted);
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}
