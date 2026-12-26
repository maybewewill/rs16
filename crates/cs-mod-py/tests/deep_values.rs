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

/// Runs `body` and gives what it noted, and how long it took.
fn work(id: &str, body: &str) -> (String, std::time::Duration) {
    let lines = body.trim().replace('\n', "\n    ");
    let body = format!("\n@mod.timer(2.0, repeat=False)\ndef work():\n    {lines}\n");
    let mut b = Bench::new(&[(id, &plugin(id, &body))]);
    b.run(1.5);
    let start = std::time::Instant::now();
    b.run(1.0);
    (b.stored(id, "said").unwrap_or_default(), start.elapsed())
}

/// One expression ends when it has compared too much, however the values are put together.
#[test]
fn much_to_compare_in_one_expression_ends() {
    let deep = "
a, b = [], []
for i in range(19):
    a, b = [a, a], [b, b]
";
    let long = "
a, b = list(range(20000)), list(range(20000))
";
    let sets = "
b = list(range(20000))
";
    for (values, expression) in [
        (deep, "b in [a] * 100"),
        (deep, "([a] * 100 + [1]).index(b)"),
        (deep, "([a] * 100).count(b)"),
        (deep, "([a] * 100).remove(b)"),
        (deep, "tuple([a] * 100).count(b)"),
        (deep, "min([a] * 100 + [b] * 100)"),
        (deep, "sorted([a, b] * 50)"),
        (long, "[a == b for i in range(5000)]"),
        (long, "[-1 in a for i in range(5000)]"),
        (long, "[a.count(-1) for i in range(5000)]"),
        (long, "[a < b for i in range(5000)]"),
        (sets, "set(b)"),
        (sets, "{i for i in b}"),
        (sets, "{i: 0 for i in b}"),
        (sets, "dict([(i, i) for i in b])"),
        (sets, "{1}.union(b)"),
    ] {
        let body = format!("{values}note(\"ready\")\n{expression}\nnote(\"done\")");
        let (said, time) = work("much", &body);
        assert_eq!(said, "ready ", "{expression}");
        assert!(time.as_secs_f32() < 5.0, "{expression}: {time:?}");
    }
    let (said, _) = work(
        "both",
        "
a = list(range(300))
note(\" and \".join([\"a == list(a)\"] * 3) != \"\")
note(a == list(a) and 299 in a and a.index(299) == 299 and a.count(5) == 1)
note(sorted(a, reverse=True) == list(range(299, -1, -1)))
note(sorted([(2, 0), (1, 1), (2, 1), (1, 0)], key=lambda p: p[0]))
note(sorted([(2, 0), (1, 1), (2, 1), (1, 0)], key=lambda p: p[0], reverse=True))
",
    );
    assert_eq!(
        said,
        "True True True [(1, 1), (1, 0), (2, 0), (2, 1)] [(2, 0), (2, 1), (1, 1), (1, 0)] "
    );
}

#[test]
fn the_order_of_lists_in_themselves_is_an_error() {
    let (said, _) = work(
        "order",
        "
a, b = [], []
a.append(a)
b.append(b)
for f in [lambda: a < b, lambda: sorted([a, b]), lambda: min([a, b])]:
    try:
        f()
    except ValueError as error:
        note(\"nested\" in str(error))
",
    );
    assert_eq!(said, "True True True ");
}

/// To look for a key costs more in a large dict or set, whatever does it.
#[test]
fn many_lookups_in_a_large_dict_end() {
    for lookup in [
        "d[7999]",
        "d[7999] = i",
        "d.get(-1)",
        "d.pop(-1, 0)",
        "d.setdefault(7999, 0)",
        "s.add(7999)",
        "s.discard(-1)",
        "-1 in d",
    ] {
        let body = format!(
            r#"
d, s = {{}}, set()

@mod.timer(0.05)
def grow():
    at = len(d)
    if at < 8000:
        for i in range(at, at + 1000):
            d[i] = i
            s.add(i)

@mod.timer(2.0, repeat=False)
def work():
    note(len(d), len(s))
    for i in range(50000):
        {lookup}
    note("done")
"#
        );
        let mut b = Bench::new(&[("many", &plugin("many", &body))]);
        b.run(1.5);
        let start = std::time::Instant::now();
        b.run(1.0);
        let said = b.stored("many", "said").unwrap_or_default();
        assert_eq!(said, "8000 8000 ", "{lookup}");
        assert!(start.elapsed().as_secs_f32() < 5.0, "{lookup}");
    }
}

/// The letters of a long text, one by one, cost what they take.
#[test]
fn a_loop_over_the_letters_of_a_long_text_does_not_hold_the_server() {
    let (said, took) = work(
        "letters",
        r#"
word, plain = "aéb", "abcd"
note(word[0], word[1], word[-1], word[-2], word[1:], word[::-1], word[1::9223372036854775807])
note(plain[0], plain[-1], plain[1:3], plain[::-1], plain[1::9223372036854775807])
for text in (word, plain):
    for i in (4, -5):
        try:
            note(text[i])
        except IndexError:
            note("none")
text, n = "x" * 19800, 0
for i in range(len(text)):
    if text[i] == "x":
        n += 1
note(n)
"#,
    );
    assert_eq!(
        said,
        "a é b é éb béa é a d bc dcba b none none none none 19800 "
    );
    assert!(took.as_millis() < 2500, "{took:?}");
    for look in ["text[i]", "text[i:i + 1]"] {
        let body =
            format!("text = \"é\" * 30000\nfor i in range(30000):\n    {look}\nnote(\"never\")");
        let (said, took) = work("long", &body);
        assert_eq!(said, "", "{look}");
        assert!(took.as_millis() < 2500, "{look}: {took:?}");
    }
}
