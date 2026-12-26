//! The module `re`.

mod bench;

use bench::said;

#[test]
fn a_plugin_uses_regular_expressions() {
    let body = r#"
import re

@mod.timer(2.0, repeat=False)
def work():
    m = re.search(r"(\d+)-(?P<w>\w+)", "ab 12-ünd x")
    note(f"{m.group(0)} {m[1]} {m.group('w')} {m.start()} {m.span(2)}")
    note(f"{m.groups()} {m.groupdict()['w']}")
    a = re.match('b', 'ab')
    b = re.match('a*', 'b')
    note(f"{a} {b is None} {re.fullmatch('a|ab', 'ab').group()}")
    note(f"{re.findall(r'[0-9]+', 'a1b22c333')} {re.findall(r'(a)(b)', 'abab')}")
    note(f"{re.split(r'[,;] *', 'a, b;c')} {re.sub('x*', '-', 'abxd')}")
    note(re.sub(r'(\w+) (\w+)', r'\2 \g<1>', 'hello world'))
    note(f"{re.subn('o', lambda m: m.group().upper(), 'foo')}")
    p = re.compile("ab", re.I)
    note(f"{p.search('xABx').group()} {p.pattern} {re.escape('a.b*')}")
    # A pattern that would search for ever ends here, within the frame's fuel.
    slow = lambda: re.search(r"(a+)+$", "a" * 40 + "b")
    for bad in (lambda: re.compile("("), lambda: m.group(9), lambda: re.sub("a", r"\5", "a"), slow):
        try:
            bad()
        except re.error:
            note("error")
        except IndexError:
            note("index")
"#;
    let seen = said(&[("words", body)], 0, 2.5);
    assert_eq!(
        seen[0],
        "12-ünd 12 ünd 3 (6, 9) ('12', 'ünd') ünd None False ab \
         ['1', '22', '333'] [('a', 'b'), ('a', 'b')] ['a', 'b', 'c'] -a-b--d- world hello \
         ('fOO', 2) AB ab a\\.b\\* error index error error"
    );
}
