//! Limits of a cvar hold for everyone who sets it.

use cs_cvar::{CVarFlags, CVarRegistry};

#[test]
fn a_value_outside_the_limits_is_set_to_the_limit() {
    let mut reg = CVarRegistry::new_empty();
    reg.register("Speed", "50", CVarFlags::NONE, "");
    assert!(!reg.set_bounds("nothing", [Some(1.0), None]));

    // The value there is now is held at once.
    assert!(reg.set_bounds("speed", [Some(1.0), Some(10.5)]));
    assert_eq!(reg.get_str("speed"), "10.5");
    assert_eq!(reg.bounds("SPEED"), [Some(1.0), Some(10.5)]);

    reg.set("speed", "0");
    assert_eq!(reg.get_str("speed"), "1.0");
    // A text is the number at its front, as everywhere.
    reg.set("speed", "7 fast");
    assert_eq!(reg.get_str("speed"), "7 fast");
    reg.execute_console_line("speed 99");
    assert_eq!(reg.get_str("speed"), "10.5");

    let before = reg.version();
    reg.set("speed", "200");
    assert_eq!(reg.version(), before, "nothing changed");

    assert!(reg.set_bounds("speed", [None, None]));
    reg.set("speed", "200");
    assert_eq!(reg.get_str("speed"), "200");
}
