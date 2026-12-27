//! `cargo xtask mod test PLUGIN`: builds the plugin when it is not Python, and lets the server run
//! its tests (`cs-server --test-plugin`, which works without cargo, too).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::mod_cli::build_mods_in;

const USAGE: &str = "\
usage: cargo xtask mod test PLUGIN [--release] [--with PLUGIN] [--test NAME] [--map NAME]
                                    [--gamedir DIR]
  PLUGIN    a file .py, .csmod or .amxx, or the folder of a plugin in any language
  --release builds the server as players get it: slow to build, but the milliseconds are real";

pub fn run(args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let (mut release, mut more) = (false, Vec::new());
    for arg in args {
        match arg.as_str() {
            "--release" => release = true,
            _ => more.push(arg),
        }
    }
    if more.is_empty() || more[0].starts_with('-') {
        return Err(USAGE.to_string());
    }
    let given = PathBuf::from(more.remove(0));
    let root = crate::mod_cli::workspace_root();
    let mut line = vec![
        "--test-plugin".into(),
        built(&given, &root)?.into_os_string(),
    ];
    if given.is_dir() {
        // The package that was built lies elsewhere, the tests stay in the folder of the plugin.
        line.extend(["--tests".into(), given.into_os_string()]);
    }
    let mut more = more.into_iter();
    while let Some(arg) = more.next() {
        let other = (arg == "--with").then(|| more.next()).flatten();
        line.push(arg.into());
        if let Some(other) = other {
            line.push(built(Path::new(&other), &root)?.into_os_string());
        }
    }

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut server = Command::new(cargo);
    server.args(["run", "--quiet", "--manifest-path"]);
    server.arg(root.join("Cargo.toml"));
    server.args(["-p", "cs-server", "--features", "mod-py"]);
    if release {
        server.arg("--release");
    }
    let status = server.arg("--").args(line).status();
    let status = status.map_err(|e| format!("cannot start the server: {e}"))?;
    Ok(status
        .code()
        .and_then(|c| u8::try_from(c).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from))
}

/// What the server can load: the file itself, or the package made of a folder.
fn built(plugin: &Path, root: &Path) -> Result<PathBuf, String> {
    if !plugin.join("mod.toml").is_file() {
        return Ok(plugin.to_path_buf());
    }
    let out = root.join("target").join("mod-test");
    let mut all = build_mods_in(plugin, &out, root)?;
    let package = all.pop().ok_or("nothing was built")?;
    Ok(package.output_path)
}
