//! A pattern nested without end is refused: it must not take the stack of the server.

use cs_amxx::Pattern;

fn compile(pattern: &str) -> Result<(), String> {
    Pattern::new(pattern, false, false, false, false).map(|_| ())
}

#[test]
fn every_way_into_a_group_counts_the_depth() {
    for pattern in [
        "(".repeat(80_000),
        "(?|".repeat(80_000),
        "(?".repeat(80_000) + "(",
    ] {
        let why = compile(&pattern).expect_err("refused");
        assert!(why.contains("too deeply nested"), "{why}");
    }
    let fine = "(?:".repeat(99) + "a" + &")".repeat(99);
    assert_eq!(compile(&fine), Ok(()));
}
