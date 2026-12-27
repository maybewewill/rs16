//! A plugin cannot bring the server down, make it stand still or take its memory, whatever it does.

use std::time::Instant;

use cs_mod_py::{parser::parse_source, vm::PyVm};

const MEMORY: usize = 4 << 20;
const FUEL: u64 = 500_000;
const MUCH_FUEL: u64 = 10_000_000;

fn new_vm() -> PyVm {
    PyVm::new("try", "try.py", MEMORY).expect("a VM")
}

/// Runs more of a plugin; gives what it prints and the error it ends with.
fn go_on(vm: &mut PyVm, source: &str, fuel: u64) -> String {
    let program = match parse_source("try.py", source) {
        Ok(program) => program,
        Err(error) => return error.to_string(),
    };
    vm.pending_logs.clear();
    let result = vm.exec_program(&program, fuel, None);
    let mut out = vm.pending_logs.join("\n");
    if let Err(error) = result {
        out.push('\n');
        out.push_str(&error.format_traceback());
    }
    out.trim_start().to_string()
}

/// Not optimized, a call of the interpreter needs several times as much of the stack.
const STACK: usize = if cfg!(debug_assertions) {
    4 << 20
} else {
    1 << 20
};

/// Goes back to itself inside of the interpreter, where no function in Python counts the calls.
#[test]
fn a_call_that_comes_back_to_itself_is_an_error_and_no_crash() {
    const DEEP: &str = "RecursionError: maximum recursion depth exceeded";
    // The program and what it says.
    let cases = [
        ("class A: pass\nA.__call__ = A()\nA()()", DEEP),
        ("class A: pass\nA.__init__ = A\nA()", DEEP),
        ("class A: pass\nA.__new__ = A\nA()", DEEP),
        (
            "class D: pass\nD.__get__ = D()\nclass A: x = D()\nA().x",
            DEEP,
        ),
        (
            "class D: pass\nD.__get__ = D()\nclass A: __call__ = D()\nA()()",
            DEEP,
        ),
        (
            "class D: pass\nD.__get__ = D()\nclass A: __add__ = D()\nA() + 1",
            DEEP,
        ),
        (
            "class A:\n    def f(self): return 1\nm = A().f\nfor i in range(10000): m = m.__call__\nprint(m())",
            DEEP,
        ),
        (
            "class A:\n    def f(self): return 1\nm = A().f\nfor i in range(50): m = m.__call__\nprint(m())",
            "1",
        ),
        (
            "f = lambda: 1\nfor i in range(20000): f = staticmethod(f)\nf()",
            DEEP,
        ),
        (
            "f = lambda: 1\nfor i in range(300): f = staticmethod(f)\nprint(f())",
            "1",
        ),
        (
            "f = lambda *a: 1\nfor i in range(20000): f = classmethod(f)\nclass A: x = f\nA.x()",
            DEEP,
        ),
        (
            "d = {}\ne = {}\nfor i in range(5000): d = {1: d}.items(); e = {1: e}.items()\nd == e",
            DEEP,
        ),
        (
            "d = {}\ne = {}\nfor i in range(5000): d = {1: d}.items(); e = {1: e}.items()\nd <= e",
            DEEP,
        ),
        (
            "d = {}\ne = {}\nfor i in range(5000): d = {1: d}.items(); e = {1: e}.items()\n(1, e) in d",
            "",
        ),
        (
            "d = {}\ne = {}\nfor i in range(20): d = {1: d}.items(); e = {1: e}.items()\nprint(d == e)",
            "True",
        ),
        (
            "class M(type): pass\nM.__instancecheck__ = M\nclass A(metaclass=M): pass\nisinstance(1, A)",
            "",
        ),
        (
            "class A: pass\nA.__getattr__ = A()\nA.__call__ = A()\nA().x",
            DEEP,
        ),
        (
            "class A: pass\nA.__iter__ = A()\nA.__call__ = A()\niter(A())",
            DEEP,
        ),
        (
            "class A: pass\nA.__eq__ = A()\nA.__call__ = A()\nA() == 1",
            DEEP,
        ),
        (
            "class A: pass\nA.__hash__ = A()\nA.__call__ = A()\nhash(A())",
            DEEP,
        ),
        (
            "class A: pass\nA.__repr__ = A()\nA.__call__ = A()\nrepr(A())",
            DEEP,
        ),
        (
            "import functools\nclass A: pass\nA.__call__ = print\nA.__call__ = functools.partial(A())\nA()()",
            DEEP,
        ),
        (
            "p = property(lambda s: 1)\nfor i in range(5000): p = property(p)\nclass A: x = p\nA().x",
            "",
        ),
        (
            "s = None\nt = None\nfor i in range(5000): s = slice(s); t = slice(t)\ns == t",
            "ValueError",
        ),
        ("s = None\nfor i in range(5000): s = slice(s)\nhash(s)", ""),
        ("s = None\nfor i in range(5000): s = slice(s)\nrepr(s)", ""),
        (
            "s = None\nfor i in range(5000): s = slice(s, [s])\nstr(s)",
            "",
        ),
        (
            "x = []\ny = []\nfor i in range(5000): x = [x]; y = [y]\nx < y",
            "ValueError",
        ),
        ("x = []\nfor i in range(5000): x = [x]\nrepr(x)", ""),
        ("x = []\nfor i in range(5000): x = {1: x}\nrepr(x)", ""),
        (
            "import json\nx = []\nfor i in range(5000): x = [x]\njson.dumps(x)",
            "",
        ),
        (
            "import copy\nx = []\nfor i in range(5000): x = [x]\ncopy.deepcopy(x)",
            "RecursionError",
        ),
        (
            "x = list[int]\nfor i in range(5000): x = list[x]\nrepr(x)",
            "",
        ),
        (
            "x = int\nfor i in range(3000): x = x | list | None\nisinstance('a', x)",
            "",
        ),
        (
            "e = f = None\nfor i in range(5000):\n    g = ValueError(e); g.__cause__ = e; g.__context__ = f; e = f = g\nraise e",
            "ValueError",
        ),
        (
            "e = None\nfor i in range(5000): e = ValueError(e)\nstr(e)\nrepr(e)",
            "",
        ),
        ("x = ()\nfor i in range(200): x = (x,)", "ValueError"),
        (
            "x = frozenset()\nfor i in range(200): x = frozenset([x])",
            "ValueError",
        ),
        (
            "x = (1,)\nfor i in range(200): x = frozenset([(x,)])",
            "ValueError",
        ),
        (
            "class A(tuple): pass\nx = A()\nfor i in range(5000): x = A((x,))\nhash(x)",
            "",
        ),
        (
            "class A(tuple): pass\nx = y = A()\nfor i in range(5000): x = A((x,)); y = A((y,))\nx == y",
            "",
        ),
        (
            "class A(tuple): pass\nx = A()\nfor i in range(5000): x = A((x,))\nrepr(x)",
            "",
        ),
        (
            "class A(tuple): pass\nx = A()\nfor i in range(5000): x = A((x,))\n{x: 1}",
            "",
        ),
        (
            "class A(list): pass\nx = A()\nfor i in range(5000): x = A([x])\nrepr(x)",
            "",
        ),
        (
            "from collections import deque\nx = y = deque()\nfor i in range(5000): x = deque([x]); y = deque([y])\nx == y",
            "ValueError",
        ),
        (
            "from collections import namedtuple\nP = namedtuple('P', 'x')\na = b = None\nfor i in range(5000): a = P(a); b = P(b)\na == b",
            "",
        ),
        (
            "import itertools\nx = iter([1])\nfor i in range(5000): x = itertools.chain(x)\nnext(x)",
            "",
        ),
        (
            "x = iter([1])\nfor i in range(5000): x = enumerate(x)\nnext(x)",
            "",
        ),
        (
            "x = iter([1])\nfor i in range(5000): x = (y for y in x)\nnext(x)",
            "",
        ),
        (
            "def g(x): yield from x\nx = iter([1])\nfor i in range(5000): x = g(x)\nnext(x)",
            "",
        ),
        (
            "class M(type):\n    def __call__(c, *a): return c(*a)\nclass A(metaclass=M): pass\nA()",
            DEEP,
        ),
        (
            "class A:\n    def __init_subclass__(c): type('B', (c,), {})\nclass B(A): pass",
            DEEP,
        ),
        (
            "class A: pass\nA.__enter__ = A.__exit__ = A()\nA.__call__ = A()\nwith A(): pass",
            DEEP,
        ),
        (
            "class A: pass\nA.__bool__ = A.__len__ = A()\nA.__call__ = A()\nnot A()",
            DEEP,
        ),
        (
            "f = lambda x: 1\nfor i in range(3000): f = (lambda g: lambda x: g(x))(f)\nmin([1, 2], key=f)",
            "",
        ),
        ("f = lambda x: min([1, 2], key=f)\nf(1)", DEEP),
        ("f = lambda x: next(map(f, [1]))\nf(1)", DEEP),
        (
            "def f(x):\n    yield from map(list, map(f, [1]))\nlist(f(1))",
            DEEP,
        ),
    ];
    let work = move || {
        let mut wrong = Vec::new();
        for (source, says) in cases {
            // The one that breaks the test program is the last one shown.
            println!("{source:?}");
            let start = Instant::now();
            let said = go_on(&mut new_vm(), source, FUEL);
            if !said.contains(says) || said.contains("SyntaxError") || said.contains("NameError") {
                wrong.push(format!("{source}\n    said: {said:.400}"));
            }
            let last = said.lines().last().unwrap_or("fine");
            println!("    {:?} {last:.100}", start.elapsed());
        }
        wrong
    };
    // Smaller than the stack of any thread of the server or of a page in a browser.
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(work);
    let wrong = thread.unwrap().join().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Nothing takes a billion steps of the interpreter that nobody counts.
#[test]
fn nothing_repeated_very_often_is_nothing_at_once() {
    let source = "from collections import deque\n\
        n = 10 ** 18\n\
        x = []\n\
        x *= n\n\
        print(x, [] * n, n * [], () * n, deque() * n, '' * n, b'' * n)";
    let start = Instant::now();
    let said = go_on(&mut new_vm(), source, FUEL);
    assert_eq!(said, "[] [] [] () deque([])  b''");
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

/// What a call leaves behind is no reason to refuse memory to the next one.
#[test]
fn after_a_memory_error_everything_goes_on() {
    let full = [
        "x = []\nwhile True: x.append([0] * 300)",
        "x = []\nwhile True: x.append('a' * 1000 + str(len(x)))",
        "x = {}\nwhile True: x[len(x)] = [0] * 1000",
        "x = ()\nwhile True: x += ((1,) * 1000,)",
    ];
    for full in full {
        let mut vm = new_vm();
        for round in 0..5 {
            let source = full.replace('\n', "\n    ");
            let said = go_on(&mut vm, &format!("def fill():\n    {source}\nfill()"), FUEL);
            assert!(said.contains("MemoryError"), "{full}: {said}");
            let used = vm.used_memory_bytes();
            assert!(used <= 2 * MEMORY, "{full}: {used} bytes");
            for more in ["[0] * 2000", "'a' * 100000", "[[] for i in range(3000)]"] {
                let said = go_on(
                    &mut vm,
                    &format!("def f(): return {more}\nprint(len(f()))"),
                    FUEL,
                );
                assert!(
                    !said.contains("Error"),
                    "{full}, round {round}, {more}: {said}"
                );
            }
        }
    }
}

/// Garbage goes before the memory counts as full, also when one step wants much at once.
#[test]
fn garbage_is_no_reason_for_a_memory_error() {
    let left = [
        "x = [[0] * 100 for i in range(1500)]",
        "x = ['a' * 1000 + str(i) for i in range(3600)]",
    ];
    let wanted = [
        "[0] * 60000",
        "list(range(60000))",
        "sorted(range(60000))",
        "list(map(float, range(60000)))",
        "'a' * 200000",
        "[i for i in range(60000)]",
        "'a,' * 30000",
        "('a,' * 30000).split(',')",
    ];
    for left in left {
        for wanted in wanted {
            let source = format!(
                "def leave():\n    {left}\n    return len(x)\ndef want(): return len({wanted})\n\
                 for i in range(5): n = leave(); m = want()\nprint(n > 0, m > 0)"
            );
            let said = go_on(&mut new_vm(), &source, MUCH_FUEL);
            assert_eq!(said, "True True", "{left}, then {wanted}");
        }
    }
}

/// What is really in use never becomes more than the limit.
#[test]
fn the_limit_of_the_memory_stands() {
    let cases = [
        "x = []\nfor i in range(100000): x.append([0] * 10)",
        "x = [{i: i} for i in range(60000)]\ny = [{i: i} for i in range(60000)]",
        "x = [0] * 60000\ny = [x + [i] for i in range(60)]",
        "x = 'a' * 200000\ny = [x + str(i) for i in range(60)]",
        "x = [float(i) for i in range(60000)]\ny = [list(map(str, x)) for i in range(9)]",
    ];
    for case in cases {
        let mut vm = new_vm();
        let said = go_on(&mut vm, case, MUCH_FUEL);
        assert!(said.contains("MemoryError"), "{case}: {said}");
        let after = go_on(&mut vm, "print(len(x) > 0)", FUEL);
        assert!(
            after == "True" || after.contains("Error"),
            "{case}: {after}"
        );
        assert!(vm.used_memory_bytes() <= 2 * MEMORY, "{case}");
    }
}

/// Work that one step starts costs steps by its size.
#[test]
fn a_large_operation_costs_many_steps() {
    // What is there, what is done, and the least that it may cost.
    let long = "s = 'a' * 200000\nt = 'a' * 199999 + 'b'";
    let keys = "s = {'a' * 90000 + str(i) for i in range(9)}\nt = set(reversed(list(s)))";
    let dicts =
        "s = {'a' * 90000 + str(i): 1 for i in range(9)}\nt = dict(reversed(list(s.items())))";
    let bytes = "s = b'a' * 200000\nt = b'a' * 99999 + b'b'";
    let big = "n = (1 << 65000) - 1";
    let cases = [
        (long, "s.find('b')", 1000),
        (long, "s.count('b')", 1000),
        (long, "s.upper()", 300),
        (long, "s.strip(t)", 300),
        (long, "s.startswith(t)", 300),
        (long, "s == t", 300),
        (long, "s < t", 300),
        (long, "'b' in s", 100),
        (long, "hash(s)", 300),
        (long, "s.title()", 1500),
        ("s = '\\u0301' * 60000 + 'Σ'", "s.title()", 1500),
        ("s = '\\u0301' * 60000 + 'Σ'", "s.istitle()", 1500),
        ("s = '\\t' * 30000", "s.expandtabs()", 300),
        (bytes, "t in s", 300),
        (bytes, "s == s[:]", 0),
        (bytes, "hash(s)", 300),
        (bytes, "s.find(t)", 100),
        (keys, "s == t", 1000),
        (keys, "s <= t", 1000),
        (keys, "s.isdisjoint(t)", 100),
        (dicts, "s == t", 1000),
        (big, "hex(n)", 100),
        (big, "hash(n)", 10),
        (big, "f'{n:b}'", 100),
        ("import random", "random.getrandbits(60000)", 200),
        ("import random", "random.seed('a' * 200000)", 10_000),
        ("t = ((int,) * 1000,) * 10", "isinstance('a', t)", 600),
        ("t = ((int,) * 1000,) * 10", "issubclass(str, t)", 600),
        (
            "x = int\nfor i in range(1000): x = x | type('A%d' % i, (), {})",
            "x | str",
            500,
        ),
        (
            "class A: pass\na = A()\nfor i in range(2000): setattr(a, 'x' + str(i), i)",
            "getattr(a, 'x1999')",
            30,
        ),
        (
            "class A: pass\na = A()\nfor i in range(500): setattr(a, 'x' * 5000 + str(1000 + i), i)",
            "getattr(a, 'x' * 5000 + '1499')",
            70,
        ),
    ];
    for (there, done, least) in cases {
        let mut used = [0, 0];
        for (times, used) in [1, 11].into_iter().zip(&mut used) {
            let mut vm = new_vm();
            let source = format!("{there}\ndef f():\n    {done}\nfor i in range({times}): f()");
            let said = go_on(&mut vm, &source, MUCH_FUEL);
            assert_eq!(said, "", "{source:.200}");
            *used = vm.fuel_used();
        }
        let cost = (used[1] - used[0]) / 10;
        assert!(cost >= least, "{done} costs {cost}: {there:.80}");
        // A call of a hook still has enough for some of them.
        assert!(cost <= 100_000, "{done} costs {cost}: {there:.80}");
    }
}

/// A long text on the stack is a copy of it, wherever it comes from.
#[test]
fn copies_of_a_long_text_fill_the_memory() {
    let cases = [
        "def f(a='a' * 262144): f()\nf()",
        "def f(*, a='a' * 262144): f()\nf()",
        "class A:\n    def f(self, b=1, a='a' * 262144): self.f(b=2)\nA().f()",
        "import functools\ndef f(a): g()\ng = functools.partial(f, 'a' * 262144)\ng()",
        "s = 'a' * 262144\ndef f(a): f(s)\nf(s)",
        "def g():\n    s = 'a' * 262144\n    def f():\n        x = s\n        f()\n    f()\ng()",
        "from collections import deque\nd = deque(['a' * 262144])\ndef f(a): f(d[0])\nf(1)",
        "class A: x = 'a' * 262144\ndef f(a): f(A.x)\nf(1)",
        "d = {1: 'a' * 262144}\ndef f(a): f(d[1])\nf(1)",
        "t = ('a' * 262144,)\ndef f(*a): f(*t, *t)\nf()",
        "s = 'a' * 262144\nx = [s] * 60000",
        "d = {1: 'a' * 262144}\ndef f(a): f(d.get(1))\nf(1)",
        "import re\nm = re.match('(a*)', 'a' * 50000)\ndef f(a): f(m.group(1))\nf(1)",
        "s = 'a' * 262144\ndef g(i):\n    def f(): pass\n    f.__name__ = s\n    return f\n\
         x = [g(i) for i in range(1000)]",
        "x = [type('a' * 60000 + str(i), (), {}) for i in range(1000)]",
    ];
    for case in cases {
        let mut vm = new_vm();
        let said = go_on(&mut vm, case, FUEL);
        assert!(said.contains("MemoryError"), "{case}: {said}");
        assert!(vm.used_memory_bytes() <= 2 * MEMORY, "{case}");
    }
}

/// What a plugin prints is kept until the call is over.
#[test]
fn what_a_call_prints_has_an_end() {
    let mut vm = new_vm();
    let source = "while True: print('a' * 200000)";
    let program = parse_source("try.py", source).unwrap();
    let error = vm.exec_program(&program, FUEL, None).unwrap_err();
    assert!(error.is_out_of_fuel(), "{error}");
    let bytes: usize = vm.pending_logs.iter().map(String::len).sum();
    assert!((1_000_000..1_400_000).contains(&bytes), "{bytes}");
}

/// The program in the file `PROGRAM` by itself, to look at its time and at the memory of the process:
/// `PROGRAM=slow.py cargo test --release --test closed_room one_program -- --ignored --nocapture`
#[test]
#[ignore = "for looking at one program"]
fn one_program() {
    let file = std::env::var("PROGRAM").expect("PROGRAM is the file");
    let source = std::fs::read_to_string(file).expect("the file");
    let work = move || {
        let mut vm = new_vm();
        let begun = Instant::now();
        let out = go_on(&mut vm, &source, FUEL);
        let (took, fuel, bytes) = (begun.elapsed(), vm.fuel_used(), vm.used_memory_bytes());
        let last = out.lines().rfind(|l| !l.starts_with("  ")).unwrap_or("");
        println!("| {took:?} fuel {fuel} memory {bytes} | {last}");
    };
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(work);
    thread.unwrap().join().unwrap();
}
