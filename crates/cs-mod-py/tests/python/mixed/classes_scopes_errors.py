class Base:
    subs = []
    def __init_subclass__(cls, /, tag=None, **k): super().__init_subclass__(**k); cls.tag = tag; Base.subs.append(cls.__name__)
class A(Base, tag="a"):
    def __init__(self, *a, **k): print("A", a, k); super().__init__()
    def hi(self): return "A.hi"
class M:
    def hi(self): return "M." + super().hi()
class B(M, A, tag="b"):
    def hi(self): return f"B.{super().hi()}"
b = B(1, x=2); print(b.hi(), B.__mro__[1].__name__, Base.subs, B.tag, [c.__name__ for c in B.mro()])
class D:
    def __set_name__(self, o, n): self.n = "_" + n
    def __get__(self, i, o=None): return self if i is None else getattr(i, self.n, "unset")
    def __set__(self, i, v):
        if v < 0: raise ValueError(f"{self.n[1:]} must be >= 0")
        setattr(i, self.n, v)
class H:
    hp = D(); ar = D()
h = H(); print(h.hp); h.hp = 5; print(h.hp, vars(h))
try: h.ar = -1
except ValueError as e: print(e)
class Ctx:
    def __init__(s, n, eat=False): s.n = n; s.eat = eat
    def __enter__(s): print("in", s.n); return s.n
    def __exit__(s, t, v, tb): print("out", s.n, t and t.__name__, v); return s.eat
with Ctx(1) as x, Ctx(2, True) as y: print(x, y); raise KeyError("k")
print("after")
def f():
    for i in range(3):
        try:
            if i == 1: continue
            if i == 2: return "ret"
            print("body", i)
        finally: print("fin", i)
    else: print("never")
print(f())
def g(a, /, b, *c, d=4, **e): return a, b, c, d, e
print(g(1, 2, 3, d=5, a=6), g(1, b=2)); 
for bad in (lambda: g(), lambda: g(1), lambda: g(a=1, b=2), lambda: g(1, 2, b=3), lambda: (lambda: 0)(1), lambda: (lambda *, k: k)(), lambda: [].append(), lambda: "a" + 1, lambda: 1 + "a", lambda: [1] + (2,), lambda: {}["x"], lambda: [][1], lambda: None.x, lambda: int("z"), lambda: 1 / 0, lambda: 1 < "a", lambda: len(5), lambda: {[]: 1}, lambda: "abc".index("z"), lambda: [1].remove(2), lambda: "%d" % "a", lambda: "{}{}".format(1), lambda: "{a}".format(), lambda: f"{1:z}", lambda: int(None), lambda: float("x"), lambda: a.b.c, lambda: zz, lambda: (1, 2).x, lambda: round("a"), lambda: sum(["a"]), lambda: max([]), lambda: sorted([1, "a"]), lambda: chr(-1), lambda: ord("ab"), lambda: "a" * "b", lambda: [1, 2][1.0], lambda: "abc"["a"], lambda: next(iter([])), lambda: dict([1]), lambda: dict([(1, 2, 3)]), lambda: range(1, 2, 0), lambda: {1}.x, lambda: b"a" + "a", lambda: "a".join([1]), lambda: "a".split(""), lambda: -"a", lambda: 5(), lambda: 5[0], lambda: print(sep=1), lambda: isinstance(1, 2), lambda: iter(1), lambda: list(1), lambda: set([[]]), lambda: "a".encode("ascii").decode("nope"), lambda: 2 ** -1 // 0, lambda: divmod(1, 0), lambda: 1 % 0, lambda: 1.0 // 0, lambda: int("1" , 99), lambda: "a".replace(1, 2), lambda: "a" in 5, lambda: 5 in "a", lambda: [].pop(), lambda: {}.pop(1), lambda: set().pop(), lambda: {}.popitem(), lambda: "x".zfill("a"), lambda: "abc".startswith(1), lambda: tuple(5), lambda: bytes(-1), lambda: bytes([300]), lambda: hash([]), lambda: min(1), lambda: abs("a"), lambda: pow(2, -1, 4), lambda: zip([1], strict=1) and list(zip([1], [1, 2], strict=True)), lambda: super().x, lambda: open):
    try: r = bad(); print("ok", type(r).__name__)
    except Exception as e: print(type(e).__name__, e, sep=": ")
