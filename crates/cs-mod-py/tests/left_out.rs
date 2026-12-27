//! What of Python is left out says so, with the line and with what to use instead. And what would
//! never end, or would take all the memory, ends.

use std::time::{Duration, Instant};

use cs_mod_py::{parser::parse_source, vm::PyVm};

/// What a program prints and the error it ends with.
fn run(source: &str, fuel: u64) -> String {
    let program = match parse_source("try.py", source) {
        Ok(program) => program,
        Err(error) => return error.to_string(),
    };
    let mut vm = PyVm::new("try", "try.py", 4 << 20).expect("a VM");
    let result = vm.exec_program(&program, fuel, None);
    let mut out = vm.pending_logs.join("\n");
    if let Err(error) = result {
        out.push('\n');
        out.push_str(&error.format_traceback());
    }
    out
}

#[test]
fn what_is_left_out_says_what_to_use() {
    // The program, the line of the error, and two parts of its text.
    let cases = [
        (
            "import os",
            1,
            "ModuleNotFoundError: No module named 'os'",
            "mod.storage",
        ),
        (
            "x = 1\nfrom os import path",
            2,
            "ModuleNotFoundError",
            "mod.read_file(name)",
        ),
        (
            "import sys",
            1,
            "ModuleNotFoundError",
            "cannot look into the interpreter",
        ),
        (
            "import subprocess",
            1,
            "ModuleNotFoundError",
            "cannot start programs",
        ),
        (
            "import socket",
            1,
            "ModuleNotFoundError",
            "mod.http_get(url, function)",
        ),
        (
            "import urllib.request",
            1,
            "ModuleNotFoundError",
            "mod.http_get(url, function)",
        ),
        ("import threading", 1, "ModuleNotFoundError", "Scheduler"),
        (
            "import asyncio",
            1,
            "ModuleNotFoundError",
            "mod.after(seconds, function)",
        ),
        (
            "import numpy",
            1,
            "ModuleNotFoundError: No module named 'numpy'",
            "",
        ),
        ("f = open('x')", 1, "PermissionError", "mod.read_file(name)"),
        (
            "def f():\n    return eval('1')\nf()",
            2,
            "`eval()`",
            "json.loads(text)",
        ),
        ("exec('x = 1')", 1, "`exec()`", "call a function instead"),
        (
            "__import__('os')",
            1,
            "`__import__()`",
            "write `import name`",
        ),
        ("input()", 1, "`input()`", "@mod.chat_command(...)"),
        ("globals()", 1, "`globals()`", "`global`"),
        ("complex(1, 2)", 1, "`complex()`", "two floats"),
        (
            "import time\n\ntime.sleep(1)",
            3,
            "time.sleep()",
            "mod.set_timer(seconds, function) or a Scheduler",
        ),
        (
            "\nasync def f(): pass",
            2,
            "SyntaxError",
            "mod.after(seconds, function)",
        ),
        (
            "def f():\n    await g()",
            2,
            "SyntaxError",
            "mod.after(seconds, function)",
        ),
        (
            "try: pass\nexcept* ValueError: pass",
            2,
            "SyntaxError",
            "use `except`",
        ),
        ("x = 5j", 1, "SyntaxError", "complex numbers"),
        (r#"x = "\N{BULLET}""#, 1, "SyntaxError", r"\uXXXX"),
        (
            "(lambda: 0).__code__ = 5",
            1,
            "AttributeError",
            "cannot be set",
        ),
        (
            "(lambda: 0).__globals__",
            1,
            "AttributeError",
            "__globals__",
        ),
    ];
    for (source, line, first, second) in cases {
        let said = run(source, 100_000);
        assert!(said.contains(&format!("line {line}")), "{source}\n{said}");
        assert!(
            said.contains(first) && said.contains(second),
            "{source}\n{said}"
        );
    }
}

/// The lines that plugins for 1.0.1 have, and those of Python 2, with what the change log says to
/// write now.
#[test]
fn old_habits_get_a_hint() {
    // The program, the error, a part of the hint, and the line as it is right.
    let cases = [
        (
            "d = {1: 1, 2: 2}\nfor k in d: del d[k]",
            "RuntimeError: dictionary changed size during iteration",
            "for key in list(d):",
            "d = {1: 1, 2: 2}\nfor k in list(d): del d[k]\nprint(d == {})",
        ),
        (
            "d = {1, 2}\nfor k in d: d.discard(k)",
            "RuntimeError: Set changed size during iteration",
            "for key in list(d):",
            "d = {1, 2}\nfor k in list(d): d.discard(k)\nprint(d == set())",
        ),
        (
            "d = {1: 2}\nd.items()[0]",
            "TypeError: 'dict_items' object is not subscriptable",
            "list(d.items())[0]",
            "d = {1: 2}\nprint(list(d.items())[0] == (1, 2))",
        ),
        (
            "d = {2: 2, 1: 1}\nd.keys().sort()",
            "AttributeError: 'dict_keys' object has no attribute 'sort'",
            "sorted(d.keys())",
            "d = {2: 2, 1: 1}\nprint(sorted(d.keys()) == [1, 2])",
        ),
        (
            "x = [2, 1]\nx.sort(lambda a, b: a - b)",
            "TypeError: sort() takes no positional arguments",
            "key=functools.cmp_to_key(f)",
            "import functools\nx = [2, 1]\nx.sort(key=functools.cmp_to_key(lambda a, b: a - b))\n\
             print(x == [1, 2])",
        ),
        (
            "'%s' % (1, 2)",
            "TypeError: not all arguments converted during string formatting",
            "f\"{value}\"",
            "pair = (1, 2)\nprint(f'{pair}' == '(1, 2)', '%s %s' % pair == '1 2')",
        ),
        (
            "n = 0\ndef f(): n += 1\nf()",
            "UnboundLocalError",
            "global n",
            "n = 0\ndef f():\n    global n\n    n += 1\nf()\nprint(n == 1)",
        ),
        (
            "'a' + 1",
            "TypeError: can only concatenate str (not \"int\") to str",
            "str(n)",
            "print('a' + str(1) == 'a1')",
        ),
        (
            "try: pass\nexcept ValueError, e: pass",
            "SyntaxError: multiple exception types must be parenthesized",
            "except ValueError as e:",
            "try: int('a')\nexcept ValueError as e: print(True)",
        ),
        (
            "{}.has_key(1)",
            "AttributeError",
            "key in d",
            "print(1 in {1: 1})",
        ),
        (
            "{}.iteritems()",
            "AttributeError",
            "d.items()",
            "print(True)",
        ),
        ("xrange(3)", "NameError", "`range`", "print(True)"),
        (
            "reduce(max, [1])",
            "NameError",
            "from functools import reduce",
            "from functools import reduce\nprint(reduce(max, [1]) == 1)",
        ),
        ("print 'a'", "SyntaxError", "print(...)", "print(True)"),
        ("x = 0777", "SyntaxError", "0o", "print(0o777 == 511)"),
    ];
    for (old, error, hint, new) in cases {
        let said = run(old, 500_000);
        assert!(said.contains(error), "{old}: {said}");
        assert!(said.contains(hint), "{old}: {said}");
        let said = run(new, 500_000);
        assert!(
            said.starts_with("True") && !said.contains("False"),
            "{new}: {said}"
        );
    }
}

#[test]
fn wrong_syntax_is_named_with_its_line() {
    let cases = [
        ("x = 1\nif x = 5: pass", 2, "Maybe you meant '=='"),
        ("for i in range(3) print(i)", 1, "expected ':'"),
        ("print 'hi'", 1, "Did you mean print(...)?"),
        (
            "def f():\npass",
            2,
            "expected an indented block after function definition on line 1",
        ),
        ("x = 'abc", 1, "unterminated string literal"),
        ("x = 1\ny = (1, 2\n", 2, "'(' was never closed"),
        ("x = [1, 2)", 1, "does not match opening parenthesis '['"),
        ("return 5", 1, "'return' outside function"),
        ("break", 1, "'break' outside loop"),
        (
            "def f(a=1, b): pass",
            1,
            "parameter without a default follows parameter with a default",
        ),
        (
            "f(a=1, 2)",
            1,
            "positional argument follows keyword argument",
        ),
        (
            "def f():\n    nonlocal q",
            2,
            "no binding for nonlocal 'q' found",
        ),
        ("x = 5 if 1", 1, "expected 'else' after 'if' expression"),
        ("f() = 5", 1, "cannot assign to function call here"),
        ("print(f'{}')", 1, "valid expression required before '}'"),
        ("x = 0777", 1, "leading zeros"),
    ];
    for (source, line, part) in cases {
        let said = run(source, 100_000);
        assert!(
            said.contains("SyntaxError") && said.contains(part),
            "{source}\n{said}"
        );
        assert!(said.contains(&format!("line {line}")), "{source}\n{said}");
    }
}

/// Each of these would take for ever, or all the memory of the computer.
#[test]
fn nothing_runs_for_ever_or_takes_all_the_memory() {
    let setup = "
class Loop:
    def __iter__(self): return self
    def __next__(self): return 1
    def __repr__(self): return repr(self)
    def __eq__(self, other): return self == other
    def __len__(self): return 10 ** 9
    def __getitem__(self, i): return i
    def __getattr__(self, name): return getattr(self, name + 'x')
    def __hash__(self): return hash(self)
class Seq:
    def __getitem__(self, i): return i
def endless():
    while True: yield 1
def deep(n):
    yield from deep(n + 1)
import itertools, re, json, functools, collections, heapq, copy, random, string, textwrap
s = 'a' * 1000
l = [0] * 1000
";
    let cases = [
        "while True: pass",
        "for x in endless(): pass",
        "list(endless())",
        "sum(endless())",
        "max(endless())",
        "0 in endless()",
        "next(deep(0))",
        "set(endless())",
        "dict.fromkeys(endless())",
        "sorted(endless())",
        "tuple(x for x in endless())",
        "a, *b = endless()",
        "print(*endless())",
        "','.join(str(x) for x in endless())",
        "all(endless())",
        "list(zip(endless(), endless()))",
        "list(map(str, endless()))",
        "list(filter(None, Loop()))",
        "[x for x in filter(lambda x: False, endless())]",
        "list(Loop())",
        "list(Seq())",
        "-1 in Seq()",
        "list(iter(lambda: 1, 2))",
        "list(itertools.count())",
        "list(itertools.cycle([1]))",
        "list(itertools.repeat(1))",
        "list(itertools.product(range(100), repeat=10))",
        "list(itertools.permutations(range(20)))",
        "for x in itertools.combinations(range(60), 30): pass",
        "collections.deque(endless(), maxlen=1)",
        "collections.Counter(endless())",
        "functools.reduce(lambda a, b: a, endless())",
        "heapq.nsmallest(1, endless())",
        "repr(Loop())",
        "print(Loop())",
        "Loop() == 1",
        "hash(Loop())",
        "Loop().nothing",
        "2 ** 10 ** 9",
        "10 ** 10 ** 10",
        "pow(3, 10 ** 8)",
        "1 << 10 ** 10",
        "x = 3\nwhile True: x = x * x",
        "x = 2 ** 60000\nwhile True: x % 7 ** 9000",
        "x = 2 ** 60000\nwhile True: str(x)",
        "int('9' * 100000)",
        "'a' * 10 ** 9",
        "[0] * 10 ** 9",
        "(0,) * 10 ** 9",
        "bytes(10 ** 9)",
        "b'a' * 10 ** 9",
        "'a'.ljust(10 ** 9)",
        "'a'.center(10 ** 9)",
        "'\\t'.expandtabs(10 ** 9)",
        "f'{1:{10 ** 9}}'",
        "f'{1.5:.{10 ** 9}f}'",
        "'%1000000000d' % 1",
        "'%.1000000000f' % 1.5",
        "'%*d' % (10 ** 9, 1)",
        "x = 'a'\nwhile True: x += x",
        "x = [1]\nwhile True: x += x",
        "x = [1]\nwhile True: x.append(x[:])",
        "x = {}\nwhile True: x = {'a': x, 'b': x}; repr(x)",
        "x = []\nfor i in range(100): x = [x, x]\nprint(x)",
        "x = []\nfor i in range(100): x = [x, x]\njson.dumps(x)",
        "x = []\ny = []\nfor i in range(100): x, y = [x, x], [y, y]\nx == y",
        "x = ()\nfor i in range(100): x = (x, x)",
        "x = frozenset()\nfor i in range(100): x = frozenset([x, (x,)])",
        "x = [[] for i in range(50)]\nwhile True: copy.deepcopy(x)",
        "l2 = l[:]\nwhile True: l2.sort()",
        "while True: l == l[:]",
        "while True: s in s + s",
        "while True: s.replace('a', 'bb')",
        "while True: s.split('a')",
        "while True: 'b' * 200000",
        "x = 'b' * 200000\nwhile True: x",
        "x = 'b' * 200000\nwhile True: x.count('bbbbc')",
        "x = 'b' * 200000\nwhile True: x.find('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbc')",
        "x = ('b' * 200000,) * 4\nwhile True: x",
        "x = ['b' * 200000] * 10\nwhile True: x + []",
        "x = ['b' * 200000] * 10\nwhile True: x[:]",
        "x = {i: 'b' * 200000 for i in range(10)}\nwhile True: x.copy()",
        "x = {i: 'b' * 200000 for i in range(10)}\nwhile True: x.values()",
        "x = {i: 'b' * 200000 for i in range(10)}\nwhile True: list(x.items())",
        "x = bytes(200000)\nwhile True: x + b'a'",
        "x = bytes(200000)\nwhile True: list(x[:60000])",
        "re.match(r'(a+)+$', 'a' * 40 + 'b')",
        "re.match(r'(a|a)*$', 'a' * 40 + 'b')",
        "re.match(r'(a*)*b', 'a' * 10000)",
        "while True: re.findall('a*?', s)",
        "while True: re.compile('(' * 50 + ')' * 50)",
        "re.compile('a' * 100000 + '{1000}{1000}{1000}')",
        "re.compile('((((a{1000}){1000}){1000}){1000})')",
        "while True: re.sub('a', 'b' * 100, s)",
        "def f(): return f()\nf()",
        "def f(): return [f() for _ in range(2)]\nf()",
        "def f(x): return sorted([1, 2], key=f)\nf(1)",
        "f = lambda: f()\nf()",
        "class A:\n    def __add__(self, o): return self + o\nA() + 1",
        "class A:\n    def __str__(self): return str(self)\nf'{A()}'",
        "class A:\n    @property\n    def x(self): return self.x\nA().x",
        "class A:\n    def __lt__(self, o): return self < o\nsorted([A(), A()])",
        "class A:\n    def __format__(self, s): return format(self, s)\nformat(A())",
        "class A:\n    def __bool__(self): return not self\nnot A()",
        "class A:\n    def __del__(self): A()\nfor i in range(100000): A()",
        "class A:\n    def __enter__(self):\n        with self: pass\n    def __exit__(self, *a): pass\nwith A(): pass",
        "class A(dict):\n    def __missing__(self, k): return self[k]\nA()[1]",
        "class A:\n    def __iter__(self): return iter(self)\nlist(A())",
        "def f():\n    try: f()\n    finally: f()\nf()",
        "def f():\n    try: return f()\n    except RecursionError: return f()\nf()",
        "while True:\n    try: 1 / 0\n    except ZeroDivisionError: pass",
        "while True:\n    try:\n        while True: pass\n    except BaseException: pass",
        "while True:\n    try: x = [0] * 60000 + [0] * 60000\n    except MemoryError: pass",
        "x = []\nwhile True:\n    try: x.append('a' * 100000)\n    except BaseException: pass",
        "def g():\n    try: yield 1\n    finally:\n        while True: pass\nh = g(); next(h); h.close()",
        "g = endless()\nwhile True: g.send(None)",
        "while True: random.shuffle(l)",
        "while True: random.sample(l, 1000)",
        "while True: textwrap.wrap(s + ' ' + s, 1)",
        "string.Template('$a' * 1000).substitute(a='b' * 1000)",
        "json.loads('[' * 100000)",
        "json.dumps({'a': Loop()}, default=lambda o: o)",
        "while True: json.loads('[' + '1,' * 1000 + '1]')",
        "while True: 'x'.join(['a'] * 60000)",
        "print('a' * 200000 % ())\nwhile True: print('a' * 200000)",
        "sum([[1]] * 60000, [])",
        "sum(((1,),) * 60000, ())",
        "list(range(10 ** 18))",
        "for i in range(10 ** 18): pass",
        "10 ** 18 - 1 in iter(range(10 ** 18))",
        "range(10 ** 18).count(5)\nwhile True: range(10 ** 18)[5:10 ** 17]",
        "x = lambda: 0\nwhile True: x = functools.partial(x)",
        "x = lambda: 0\nfor i in range(5000): x = functools.partial(x)\nx()",
        "x = iter([1])\nwhile True: x = map(str, x)",
        "x = 0\nfor i in range(5000): x = -(-x + 1)\nwhile True: x += 1.5",
        "def d(f): return lambda: f()\nf = lambda: 1\nfor i in range(5000): f = d(f)\nf()",
        "class A: pass\nwhile True: A = type('A', (A,), {})",
        "while True: type('A', (), {str(i): i for i in range(100)})",
        "x = {}\nfor i in range(5000): x = {1: x}\nstr(x)",
        "e = None\nwhile True:\n    n = ValueError(e); n.__cause__ = e; e = n",
        "def f(n):\n    match n:\n        case [*_, x]: return f([x, x])\nf([1])",
    ];
    let mut wrong = Vec::new();
    for case in cases {
        // The one that breaks the test program is the last one shown.
        println!("{case:?}");
        let start = Instant::now();
        let said = run(&format!("{setup}\n{case}\n"), 500_000);
        let took = start.elapsed();
        let ends = ["OutOfFuel", "Error"];
        let fine = [
            "x == y",
            "deque",
            "class A:\n    def __del__",
            "sum(",
            "Template",
            "partial",
            "d(f)",
            "str(x)",
        ];
        let ended = ends.iter().any(|end| said.contains(end));
        if !ended && !fine.iter().any(|f| case.contains(f)) {
            wrong.push(format!("does not end with an error: {case}\n{said:.300}"));
        }
        if said.contains("SyntaxError") || said.contains("NameError") {
            wrong.push(format!("does not run: {case}\n{said:.300}"));
        }
        if took > Duration::from_secs(4) {
            wrong.push(format!("{took:?} {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A loop may use much more memory than there is, if it gives it back.
#[test]
fn memory_given_back_is_free_again() {
    let cases = [
        "n = 0\nfor i in range(3000):\n    for j in range(100): n += 1\nprint(n == 300000)",
        "for i in range(3000): x = [i] * 1000\nprint(len(x) == 1000)",
        "for i in range(3000): x = {j: str(j) for j in range(20)}\nprint(len(x) == 20)",
        "for i in range(3000): x = 'a' * 10000 + str(i)\nprint(len(x) == 10004)",
        "for i in range(2000): x = sorted(list(range(100)), reverse=True)\nprint(x[0] == 99)",
        "class A:\n    def __init__(self): self.me = self; self.l = [0] * 100\nfor i in range(5000): a = A()\nprint(a.me is a)",
        "def g():\n    l = [0] * 1000\n    yield len(l)\nprint(sum(next(g()) for i in range(3000)) == 3000000)",
        "x = []\nfor i in range(200):\n    for j in range(500): x.append('text' * 5)\n    x.clear()\nprint(x == [])",
        "x = {}\nfor i in range(100000):\n    x[i % 50] = 'text' * 5\n    if i % 50 == 49: x.clear()\nprint(x == {})",
        "f = lambda *a, **k: (a, k)\nfor i in range(20000): r = f(i, [i], x={i: i})\nprint(r[0][0] == 19999)",
        "for i in range(20000):\n    try: raise ValueError([i] * 50)\n    except ValueError as e: n = e.args[0][0]\nprint(n == 19999)",
        "import copy\nx = [[i] * 50 for i in range(20)]\nfor i in range(200): y = copy.deepcopy(x)\nprint(y == x)",
        "x = {1}\nfor i in range(50000):\n    x.add(i); x.discard(i - 5)\nprint(len(x) <= 7)",
        "from collections import deque\nx = deque(maxlen=5)\nfor i in range(20000): x.append([i] * 20)\nprint(len(x) == 5)",
    ];
    for case in cases {
        assert_eq!(run(case, 10_000_000), "True", "{case}");
    }
}
