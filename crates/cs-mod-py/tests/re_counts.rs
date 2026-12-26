//! The module `re` says when a text has more matches than one call gives.

mod bench;

use bench::said;

#[test]
fn too_many_matches_are_an_error_and_not_a_short_answer() {
    let body = r#"
import re

@mod.timer(2.0, repeat=False)
def work():
    text = "a" * 5000
    for call in (lambda: re.sub("a", "b", text), lambda: re.subn("a", "b", text),
                 lambda: re.findall("a", text), lambda: re.finditer("a", text),
                 lambda: re.split("a", text), lambda: re.split("a", text, 10000)):
        try:
            call()
            note("short")
        except re.error as error:
            note("4096" in str(error))
    note(len(re.sub("a", "b", text, count=3)), len(re.split("a", text, 4096)))
    note(len(re.findall("a", "a" * 4096)))
    note(len(re.finditer("a", "a" * 4096 + "b" * 50000)))
"#;
    let seen = said(&[("words", body)], 0, 2.5);
    assert_eq!(seen[0], "True True True True True True 5000 4097 4096 4096");
}
