from dataclasses import dataclass, field, asdict, astuple, replace, fields, is_dataclass, FrozenInstanceError
@dataclass(order=True)
class Item: name: str; price: int = 0; tags: list = field(default_factory=list, compare=False, repr=False)
a, b = Item("ak", 2500), Item("awp", 4750, ["sniper"]); print(a, b, a == Item("ak", 2500, ["x"]), a < b, sorted([b, a])[0].name, asdict(b), astuple(a), replace(a, price=1), [f.name for f in fields(a)], is_dataclass(a), is_dataclass(5)); a.tags.append(1); print(Item("x").tags)
@dataclass(frozen=True)
class Pos:
    x: float; y: float = 0.0
    def __post_init__(self): object.__setattr__(self, "x", float(self.x))
    @property
    def size(self): return (self.x ** 2 + self.y ** 2) ** 0.5
p = Pos(3, 4); print(p, p.size, {p: 1}[Pos(3, 4)], hash(p) == hash(Pos(3.0, 4)))
try: p.x = 5
except FrozenInstanceError as e: print(type(e).__name__, e)
@dataclass
class Base: a: int; b: int = 2
@dataclass
class More(Base):
    c: int = 3
    total: int = field(init=False)
    def __post_init__(self): self.total = self.a + self.b + self.c
print(More(1), More(1, c=9).total, More(1) == More(1), More(1) == Base(1))
@dataclass(kw_only=True, slots=True)
class K: x: int; y: int = 1
print(K(x=1)); 
for f in (lambda: Item(), lambda: Item("a", 1, [], 4), lambda: K(1), lambda: Item("a", nope=1), lambda: hash(Item("a")), lambda: a < 5):
    try: f()
    except TypeError as e: print(e)
