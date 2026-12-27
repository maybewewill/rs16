def outer():
    n = 0; log = []
    def inc(k=1):
        nonlocal n; n += k; log.append(n); return n
    return inc, lambda: (n, log)
i, s = outer(); i(); i(5); print(s())
fs = [lambda x=i: x for i in range(3)]; gs = [lambda: i for i in range(3)]; print([f() for f in fs], [g() for g in gs])
match {"cmd": "give", "who": {"id": 3, "n": "al"}, "z": [1, 2, 3]}:
    case {"cmd": "take"}: print("no")
    case {"cmd": "give" | "gift" as c, "who": {"id": int(i), **rest}, "z": [first, *mid]} if i > 2: print(c, i, rest, first, mid)
for v in (0, 1.5, "s", None, True, (1, 2), [1, [2, 3]], {"a": 1}, -3, b"x", {1}):
    match v:
        case True | None: print("tn", v)
        case 0: print("zero")
        case int() | float() as n if n < 0: print("neg", n)
        case float(x): print("float", x)
        case str(s): print("str", s)
        case [a, [b, c]]: print("nested", a, b, c)
        case (a, b): print("pair", a, b)
        case {"a": x}: print("map", x)
        case bytes(): print("bytes")
        case _: print("other", v)
x, (y, *z), w = 1, (2, 3, 4), 5; print(x, y, z, w); a = b = []; a.append(1); print(b); a[1:1] = [7, 8]; a[::2] = "xy"; del a[0]; print(a)
print({**{"a": 1}, "b": 2, **{"a": 3}}, [*range(3), *"ab"], {*[1, 2], 2}, (*[1], 2)); q = {"a": 1} | {"b": 2}; q |= {"c": 3}; print(q)
print(f"{3.14159:.2f} {1234567:,} {1234567.891:_.1f} {255:#x} {255:08b} {-5:+d} {'ab':*^6} {'x'!r:>5} {0.256:.1%} {1e10:g} {1e-7} {10**20} {True:d} {5:05} {-5:05} {3.0} {1/3:.3e} {'q':<3}|")
w = 7; print(f"{'a':>{w}} {3.14159:{w}.{2}f} {w=} {w + 1 = } {w!r} {{}} {'nested ' + f'{w}'} {"same quotes" + str({"a": 1}["a"])}")
print("%s %r %5.1f %-5s| %05d %x %% %c" % ("a", "b", 2.55, "c", 42, 255, "z"), "%(a)s-%(b)03d" % {"a": 1, "b": 2}, "{0}{1}{0} {x[0]} {y.real} {:>4}".format(1, 2, x=[9], y=3) if False else "{0}{1}{0} {x[0]} {y.real} {2:>4}".format(1, 2, 3, x=[9], y=3))
print(round(2.5), round(3.5), round(-2.5), round(2.675, 2), round(1234, -2), 7 // -2, -7 % 3, 7.5 // 2, -7.5 % 2, divmod(-7, 2), 2 ** 0.5, 10 ** -2, 1e16, 1e15, 0.1 + 0.2, 1e22, 1.0, -0.0, float("inf"), float("nan"), 5 / 2, 4 / 2)
print("Straße".upper(), "ǅ".lower(), "İ".lower() == "i̇", "ß".casefold(), "aBc".swapcase(), "hello world".title(), "they're bill's".title(), "a,b,,c".split(","), " a  b ".split(), "a\nb\r\nc".splitlines(), "abcabc".rfind("b"), "x=1=2".partition("="), "x=1=2".rpartition("="), "abc".center(8, "*"), "42".zfill(5), "-42".zfill(5), "a.b".isidentifier(), "abc".translate(str.maketrans("ab", "xy", "c")), "xxabxx".strip("x"), "Ab1".isalnum(), "١".isdigit(), "½".isnumeric())
print(sorted("bAc", key=str.lower), sorted([3, 1, 2], reverse=True), list(map(lambda a, b: a + b, [1, 2], [3, 4])), list(filter(None, [0, 1, "", "a"])), list(zip(*[(1, 2), (3, 4)])), any([]), all([]), sum([[1], [2]], []), min("b", "a", key=ord), list(enumerate("ab", 1)), list(reversed([1, 2])), type(1) == int, type("") is str, isinstance(True, int), callable(print), hash(1) == hash(1.0) == hash(True))
class E1(Exception):
    def __init__(self, code, msg="m"): super().__init__(msg); self.code = code
class E2(E1): ...
try:
    try: raise E2(5, "boom")
    except E1 as e: raise ValueError("wrap") from e
except ValueError as e: print(repr(e), repr(e.__cause__), e.__cause__.code, e.args, e.__suppress_context__, isinstance(e.__cause__, E1))
e = ValueError("a"); e.add_note("n1"); print(e.__notes__)
def gen():
    try:
        while True:
            r = yield 1
            print("got", r)
    except GeneratorExit: print("closed")
    except KeyError as e: print("key", e); yield 2
g = gen(); next(g); g.send("hi"); print(g.throw(KeyError("k"))); g.close()
def d():
    r = yield from sub(); print("sub gave", r); yield 9
def sub(): x = yield 1; print(x); return "R"
g = d(); print(next(g), g.send("S"))
print(*(f"{k}={v}" for k, v in {"a": 1}.items()), sep=";", end="!\n"); print((lambda *a, **k: (a, k))(*[1, 2], **{"z": 3})); print(int("0x1f", 16), int("0b11", 0), int(" 42 "), int("1_000"), bin(-5), oct(8), hex(255), (5).bit_length(), (1.5).as_integer_ratio(), (255).to_bytes(2, "big"), int.from_bytes(b"\x01\x00", "big"), 0b101, 0o17, 0xFF, 1_000)
global_x = 1
def up():
    global global_x; global_x += 1
up(); print(global_x, "global_x" in dir())
print(1 if 0 else 2, 0 or "a", 1 and 0, not 5, 1 < 2 < 3 > 2, None is None, [] == [], () is (), "a" < "b", [1, 2] < [1, 3], {1, 2} <= {1, 2, 3}, {1, 2} ^ {2, 3}, 3 in {3: 1}, ~5, 5 ^ 3, 5 & 3 | 8, 1 << 4 >> 2)
