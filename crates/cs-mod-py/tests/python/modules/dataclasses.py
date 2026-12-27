from dataclasses import dataclass, field, asdict, astuple, replace, fields, is_dataclass, FrozenInstanceError, KW_ONLY, InitVar, make_dataclass
from typing import ClassVar
@dataclass
class P:
    x: int
    y: int = 0
    tags: list = field(default_factory=list)
    total: ClassVar[int] = 5
    def area(self): return self.x * self.y
p = P(1, 2); print(p, p == P(1, 2), p != P(2), p.area(), P.total, asdict(p), astuple(p), replace(p, x=9), [f.name for f in fields(p)], is_dataclass(P), is_dataclass(5))
p.tags.append(1); print(P(1).tags, p, P(3, tags=["a"]), P.__match_args__)
@dataclass(order=True)
class V:
    major: int
    minor: int = 0
    name: str = field(default="", compare=False)
print(V(1, 2) < V(1, 3), sorted([V(2), V(1, 5), V(1)]), V(1, 0, "a") == V(1, 0, "b"), max(V(1), V(3)))
@dataclass(frozen=True)
class F:
    a: int
    b: str = field(default="s", repr=False)
f = F(1); print(f, hash(f) == hash(F(1)), {f: 1}[F(1)])
def t(fn):
    try:
        print(fn())
    except Exception as e:
        print(type(e).__name__, "|", e)
def seta(): f.a = 5
t(seta)
def dela(): del f.a
t(dela); t(lambda: P()); t(lambda: P(1, 2, 3, 4)); t(lambda: P(1, z=2)); t(lambda: hash(p)); t(lambda: V(1) < 5); t(lambda: asdict(5)); t(lambda: replace(f, q=1))
@dataclass
class Post:
    w: int
    h: int
    area: int = field(init=False)
    scale: InitVar[int] = 1
    def __post_init__(self, scale): self.area = self.w * self.h * scale
print(Post(2, 3), Post(2, 3, 10).area)
@dataclass
class Base:
    a: int = 1
@dataclass
class Kid(Base):
    b: int = 2
    _: KW_ONLY
    c: int = 3
print(Kid(), Kid(5, 6, c=7), isinstance(Kid(), Base)); t(lambda: Kid(1, 2, 3))
@dataclass
class Tree:
    v: int
    kids: "list[Tree]" = field(default_factory=list)
tr = Tree(1, [Tree(2), Tree(3, [Tree(4)])]); print(tr); print(asdict(tr))
def bad():
    @dataclass
    class B:
        x: list = []
t(bad)
def bad2():
    @dataclass
    class B:
        x: int = 1
        y: int
t(bad2)
@dataclass(eq=False)
class NoEq: x: int = 1
print(NoEq() == NoEq(), NoEq())
@dataclass(slots=True)
class Sl: x: int = 1
s = Sl(4); print(s); 
def sets(): s.q = 1
t(sets)
@dataclass(kw_only=True)
class Kw:
    a: int
    b: int = 2
print(Kw(a=1)); t(lambda: Kw(1)); t(lambda: Kw())
M = make_dataclass("M", ["x", ("y", int, 5)]); print(M(1))
@dataclass
class R:
    x: int
    def __repr__(self): return "own"
print(R(1))
match P(1, 2):
    case P(x=1, y=yy): print("y", yy)
