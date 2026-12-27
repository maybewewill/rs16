from enum import *
class Color(Enum):
    RED = 1
    GREEN = 2
    CRIMSON = 1
    def nice(self): return self.name.title()
    @classmethod
    def default(cls): return cls.GREEN
    @property
    def double(self): return self.value * 2
c = Color.RED; print(c, repr(c), c.name, c.value, Color(2), Color["GREEN"], c is Color.RED, c == Color.RED, c == 1, c != Color.GREEN, Color.CRIMSON, Color.CRIMSON is c, c.nice(), Color.default(), c.double)
print(list(Color), len(Color), [x.name for x in Color], list(Color.__members__), {c: 1}[Color.RED], c in Color, isinstance(c, Color), type(c), Color, 1 in Color, 9 in Color, f"{c}", f"{c:>12}", hash(c) == hash(Color.RED))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: Color(9)); t(lambda: Color["X"]); t(lambda: Color.NOPE); t(lambda: c < Color.GREEN); t(lambda: Color())
def seta(): Color.RED = 5
t(seta)
def setv(): c.value = 5
t(setv)
def ext():
    class More(Color): X = 1
t(ext)
class A(Enum):
    X = auto(); Y = auto(); Z = 10; W = auto()
print([(a.name, a.value) for a in A])
class I(IntEnum):
    LOW = 1; HIGH = 5
print(I.LOW, repr(I.LOW), I.LOW < I.HIGH, I.HIGH + 1, I.LOW == 1, sorted([I.HIGH, I.LOW]), I(5), f"{I.HIGH:03}", [10, 20][I.LOW], max(I), {1: "a"}[I.LOW], int(I.HIGH), str(I.HIGH), "%d" % I.LOW)
class S(StrEnum):
    A = auto(); B = "bee"
print(S.A, repr(S.B), S.B == "bee", S("bee"), S.B.upper(), f"{S.A}", {"bee": 1}[S.B], ", ".join(S))
class M(str, Enum):
    X = "x"
print(M.X, M.X == "x", M.X.value, repr(M.X), f"{M.X}", M("x"))
class Planet(Enum):
    EARTH = (5.97e24, 6.37e6); MARS = (6.4e23, 3.39e6)
    def __init__(self, mass, radius): self.mass, self.radius = mass, radius
print(Planet.EARTH.mass, Planet.MARS.value, Planet((6.4e23, 3.39e6)), Planet.MARS)
class P(Flag):
    R = auto(); W = auto(); X = auto(); RW = R | W
p = P.R | P.X; print(p, repr(p), p.value, P.R in p, P.W in p, bool(P(0)), P(0), repr(P(0)), ~P.R, p & P.R, p ^ P.R, list(p), list(P), P.RW, P(3) is P.RW, len(p), P.RW.name)
t(lambda: P(99))
class IF(IntFlag):
    A = 1; B = 2
print(IF.A | IF.B, repr(IF.A | IF.B), IF.A | 8, repr(IF(9)), IF.A + 1, IF(3) & 1)
@unique
class U(Enum): A = 1
def dup():
    @unique
    class D(Enum): A = 1; B = 1
t(dup)
F = Enum("F", "ONE TWO"); print(F.TWO, list(F)); G = Enum("G", {"a": 5}); print(G.a.value)
class Miss(Enum):
    A = "a"
    @classmethod
    def _missing_(cls, v): return cls.A if isinstance(v, str) and v.lower() == "a" else None
print(Miss("A")); t(lambda: Miss("z"))
match c:
    case Color.GREEN: print("green")
    case Color.RED: print("matched red")
class State(Enum):
    IDLE = "idle"; RUN = "run"
    def next(self): return State.RUN if self is State.IDLE else State.IDLE
print(State.IDLE.next().next(), {s: s.next() for s in State})
class N(Enum):
    def _generate_next_value_(name, start, count, last): return name * 2
    AB = auto(); C = auto()
print([n.value for n in N])
