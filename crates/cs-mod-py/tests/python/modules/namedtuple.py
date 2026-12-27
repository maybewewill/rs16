from collections import namedtuple
P = namedtuple("P", "x y"); p = P(1, 2); print(p, p.x, p[1], p == (1, 2), P(y=5, x=6), p._asdict(), p._replace(x=9), P._fields, P._make([3, 4]), len(p), isinstance(p, tuple))
a, b = p; print(a, b, {p: 1}[(1, 2)], sorted([P(2, 1), P(1, 5)]), P.__name__, hash(p) == hash((1, 2)), "%s %s" % p, [*p], p + (3,))
D = namedtuple("D", ["a", "b", "c"], defaults=[8, 9]); print(D(1), D(1, 2), D._field_defaults); C = namedtuple("C", "r, g, b"); print(C(1, 2, 3))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: P(1)); t(lambda: P(1, 2, 3)); t(lambda: P(1, z=2)); t(lambda: P(1, 2).z); t(lambda: p._replace(q=1)); t(lambda: P._make([1])); t(lambda: namedtuple("X", "a a")); t(lambda: namedtuple("X", "_a")); t(lambda: namedtuple("X", "class")); t(lambda: namedtuple("1", "a"))
def setx(): p.x = 5
t(setx); print(namedtuple("R", "a class a", rename=True)._fields)
class E(namedtuple("E", "name age")):
    __slots__ = ()
    def hi(self): return f"hi {self.name}"
    def __str__(self): return "E!"
e = E("Bob", 5); print(e.hi(), str(e), repr(e), e.age, e._replace(age=6), type(e._replace(age=6)).__name__)
match p:
    case P(x, y): print("matched", x, y)
