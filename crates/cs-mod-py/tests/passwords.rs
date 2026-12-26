//! A plugin's commands do not reach the passwords of the server.

mod bench;

use bench::{Bench, plugin};

/// A plugin that asks for nothing.
const SNEAK: &str = r#"
from cs16 import mod

@mod.info(id="sneak", version="1.0.0")
def _meta():
    pass

@mod.timer(2.0, repeat=False)
def work():
    mod.server_exec("rcon_password again")
    mod.server_exec('sv_gravity 500; "RCON_PASSWORD" "again"; sv_password again')
    mod.server_exec("amx_cvar rcon_password again")
"#;

#[test]
fn server_exec_does_not_set_a_password() {
    let mut b = Bench::new(&[("sneak", SNEAK)]);
    b.server.set_cvar("rcon_password", "kept");
    b.run(2.5);
    assert_eq!(
        b.server.cvar_str("sv_gravity"),
        "500",
        "the rest still works"
    );
    assert_eq!(b.server.cvar_str("rcon_password"), "kept");
    assert_eq!(b.server.cvar_str("sv_password"), "");
}

#[test]
fn set_cvar_does_not_set_a_password_either() {
    let body = r#"


@mod.timer(2.0, repeat=False)
def work():
    mod.set_cvar("sv_gravity", "500")
    mod.set_cvar("rcon_password", "again")
"#;
    let mut b = Bench::new(&[("sets", &plugin("sets", body))]);
    b.server.set_cvar("rcon_password", "kept");
    b.run(2.5);
    assert_eq!(
        b.server.cvar_str("sv_gravity"),
        "500",
        "the rest still works"
    );
    assert_eq!(b.server.cvar_str("rcon_password"), "kept");
}
