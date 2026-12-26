//! What `re` keeps counts against a plugin's memory, and what it compiles against its fuel.

mod bench;

use bench::{Bench, plugin};

/// Whether `body` got through to its end in one call.
fn finishes(body: &str) -> bool {
    let body = format!(
        "import re\n\n@mod.timer(2.0, repeat=False)\ndef work():\n{body}\n    note('end')\n"
    );
    let mut b = Bench::new(&[("words", &plugin("words", &body))]);
    b.run(2.5);
    let said = b.stored("words", "said").unwrap_or_default();
    said.contains("end")
}

#[test]
fn compiled_patterns_are_as_large_as_they_are() {
    let body = r#"
    kept = []
    for i in range(40):
        kept.append(re.compile("(?:a{999}){9}"))
"#;
    assert!(!finishes(body), "40 large patterns fit in 4 MiB");
}

#[test]
fn compiling_costs_by_what_comes_out() {
    let body = r#"
    for i in range(200):
        re.search("(?:a{999}){99}", "")
"#;
    assert!(!finishes(body), "200 compiles of 100000 steps in one call");
}

#[test]
fn a_kept_match_keeps_its_text() {
    let body = r#"
    kept = []
    for i in range(100):
        kept.append(re.search("a", "a" * 60000))
"#;
    assert!(!finishes(body), "6 MB of texts fit in 4 MiB");
}

#[test]
fn a_pattern_has_a_length_limit() {
    let body = r#"
    try:
        re.compile("a" * 9000)
    except re.error:
        note("end")
        return
    return
"#;
    assert!(finishes(body), "a pattern of 9000 bytes is refused");
}

#[test]
fn everyday_use_stays_within_the_limits() {
    let body = r#"
    kept = [re.compile(r"^(\w+)\s*=\s*(\d+)$") for i in range(100)]
    for i in range(500):
        re.search(r"(\d+)", "frags 12")
    text = "a" * 4096 + "b" * 50000
    for i in range(3):
        found = re.finditer("a", text)
"#;
    assert!(finishes(body));
}
