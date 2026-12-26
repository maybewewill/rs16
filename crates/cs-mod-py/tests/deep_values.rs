//! A list may contain itself: what walks through one has to stop, not take the server's stack.

mod bench;

use bench::{Bench, plugin};

#[test]
fn a_list_in_itself_ends_neither_a_call_nor_a_comparison() {
    let body = r#"
from cs16 import Vault

@mod.timer(2.0, repeat=False)
def work():
    a, b = [], []
    a.append(a)
    b.append(b)
    try:
        note(a == b)
    except ValueError:
        note("endless")
    try:
        Vault("v").set("k", a)
    except ValueError as error:
        note("deep" in str(error))
    wide = []
    for i in range(20):
        wide.append(wide)
    try:
        Vault("v").set("k", wide)
    except ValueError:
        note("wide")
"#;
    let mut b = Bench::new(&[("loops", &plugin("loops", body))]);
    b.run(2.5);
    assert_eq!(
        b.stored("loops", "said").as_deref(),
        Some("endless True wide ")
    );
}

/// A tuple is copied and dropped level by level: it is only so deep.
#[test]
fn a_very_deep_tuple_is_an_error_and_not_the_end_of_the_server() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def work():
    t = ()
    try:
        for i in range(3000):
            t = ((((((((((t,),),),),),),),),),)
    except ValueError as error:
        note("nested" in str(error))
    pairs = [()]
    try:
        for i in range(3000):
            pairs = zip([pairs[0]])
    except ValueError:
        note("zip")
    fine = ()
    for i in range(90):
        fine = (fine,)
    note(fine == fine)

@mod.timer(2.2, repeat=False)
def rows():
    a, b, d = [], [], {}
    for i in range(7000):
        a, b, d = [a], [b], {"d": d}
    x, y = [], []
    for i in range(22):
        x, y = [x, x], [y, y]
    for left, right in ((a, b), (x, y)):
        try:
            note(left == right)
        except ValueError:
            note("compare")
    note(d == {"d": {}}, len(str(a)) > 0, len(str(d)) > 0)
    for walk in (lambda: json.dumps(a), lambda: json.dumps(d), lambda: Vault("v").set("k", a)):
        try:
            walk()
            note("walked")
        except TypeError:
            note("no")
        except ValueError:
            note("no")

import json
from cs16 import Vault
"#;
    let mut b = Bench::new(&[("loops", &plugin("loops", body))]);
    b.run(2.5);
    assert_eq!(
        b.stored("loops", "said").as_deref(),
        Some("True zip True compare compare False True True no no no ")
    );
}

/// The comparison that gives up is the one that says so, not the next line.
#[test]
fn a_comparison_given_up_in_a_method_does_not_come_back_later() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def work():
    x, y = [], []
    for i in range(22):
        x, y = [x, x], [y, y]
    try:
        [x].index(y)
    except ValueError as error:
        note("compare" in str(error))
    note("after")
"#;
    let mut b = Bench::new(&[("loops", &plugin("loops", body))]);
    b.run(2.5);
    assert_eq!(b.stored("loops", "said").as_deref(), Some("True after "));
}

/// `zip`, `enumerate` and `items` make tuples of their own, also without an expression for them.
#[test]
fn the_tuples_that_builtins_make_are_only_so_deep() {
    let body = r#"
@mod.timer(2.0, repeat=False)
def work():
    x, y, d = [()], [()], {0: ()}
    for name, once in (("zip", lambda v: zip(v)), ("enumerate", lambda v: enumerate(v)),
                       ("items", lambda v: dict(enumerate(v.items())))):
        value = d if name == "items" else [()]
        try:
            for i in range(30000 if name != "items" else 3000):
                value = once(value)
        except ValueError as error:
            note(name, "nested" in str(error))
"#;
    let mut b = Bench::new(&[("loops", &plugin("loops", body))]);
    b.run(2.5);
    assert_eq!(
        b.stored("loops", "said").as_deref(),
        Some("zip True enumerate True items True ")
    );
}
