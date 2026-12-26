//! Dedicated headless 100 Hz Counter-Strike 1.6 Rust server (`cs-server`).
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

use tracing_subscriber::EnvFilter;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let testing = args.iter().any(|a| a == "--test-plugin");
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
        Ok(0) => {}
        Ok(code) => std::process::exit(code.into()),
        Err(_) => std::process::exit(1),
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
