//! The dedicated server of ReStrike (`cs-server`).
//!
//! It is the Protocol 48 server for the original client and for `cs-client` (see
//! `proto48.rs`): `cargo run -p cs-server -- --map de_dust2` runs the game of
//! `cs-game`; add `--walk-game` for the minimal walking-only `WalkGame` of `cs-engine`.
//! Optional `--web-port` enables HTTP/WebSocket browser hosting and `--webtransport-port`
//! (with optional `--wt-cert` / `--wt-key` PEM files) enables HTTP/3 WebTransport datagrams.
//! The `--proto48` flag of the earlier two-mode server is still accepted and does nothing.

mod admin_http;
mod console_io;
mod proto48;
mod replays;
#[cfg(feature = "mod-py")]
mod test_plugin;
mod voice_bridge;

use std::process::ExitCode;

use cs_local::map_check::many::{self, Program};
use tracing_subscriber::EnvFilter;

/// `cs-server --check-maps FILE|FOLDER...`: says what is wrong with maps, without a network.
const CHECK_MAPS: Program = Program {
    command: "cs-server --check-maps",
    one: "--check-one-map",
    sentences: true,
    out: None,
};

/// The check of maps, when the words of the command line ask for it.
fn check_maps(args: &[String]) -> Option<ExitCode> {
    let words = |not: &'static str| args.iter().filter(move |a| *a != not).cloned();
    let checked = if args.iter().any(|a| a == CHECK_MAPS.one) {
        many::run_one(&CHECK_MAPS, words(CHECK_MAPS.one))
    } else if args.iter().any(|a| a == "--check-maps") {
        many::run_many(&CHECK_MAPS, words("--check-maps"))
    } else {
        return None;
    };
    Some(checked.unwrap_or_else(|error| {
        eprintln!("error: {error}");
        ExitCode::from(2)
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = check_maps(&args) {
        return code;
    }
    let testing = args.iter().any(|a| a == "--test-plugin");
    if !testing && args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", proto48::HELP);
        return ExitCode::SUCCESS;
    }
    // A run of tests says itself what went wrong; RUST_LOG=info shows what the plugin prints.
    let usual = if testing { "off" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(usual)),
        )
        .init();

    // Run on an 8 MiB stack thread (matching Linux's default main stack) so unoptimized
    // Windows dev builds loading unified WASM/Python/AMXX mod hosts do not overflow the
    // OS's 1 MiB default main-thread stack.
    let handle = std::thread::Builder::new()
        .name("cs-server-main".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || match testing {
            true => test_plugin(&args),
            false => proto48::run(&args),
        })
        .expect("spawn cs-server main thread");
    match handle.join() {
        Ok(code) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(feature = "mod-py")]
fn test_plugin(args: &[String]) -> u8 {
    test_plugin::main(args)
}

#[cfg(not(feature = "mod-py"))]
fn test_plugin(_: &[String]) -> u8 {
    eprintln!("this server was built without Python (`--features mod-py`), so it runs no tests");
    2
}
