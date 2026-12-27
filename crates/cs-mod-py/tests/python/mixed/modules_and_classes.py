from __future__ import annotations
import enum, dataclasses, typing as t, collections as c, functools as ft, itertools as it, contextlib, abc, operator, copy, bisect, heapq, statistics, textwrap, string, re, json, math, random, time, datetime as dt
class Weapon(enum.StrEnum):
    AK = enum.auto(); M4 = "m4a1"
class Perm(enum.IntFlag):
    READ = 1; WRITE = 2; ALL = READ | WRITE
print(Weapon.AK, repr(Weapon.M4), f"{Weapon.AK:>5}", Weapon("ak") is Weapon.AK, "m4a1" in Weapon, Perm.ALL & ~Perm.READ, Perm(3), Perm.READ in Perm.ALL, list(Perm.ALL), Perm(0), bool(Perm(0)))
@dataclasses.dataclass(order=True, slots=True, kw_only=False)
class P:
    score: int; name: str = dataclasses.field(compare=False, default="x"); tags: set[str] = dataclasses.field(default_factory=set, repr=False)
    def __post_init__(self): self.name = self.name.title()
a, b = P(3, "al"), P(1, "bo cy"); print(sorted([a, b]), a > b, dataclasses.replace(a, score=9), dataclasses.asdict(b), dataclasses.astuple(a), [f.name for f in dataclasses.fields(P)])
try: a.zz = 1
except AttributeError as e: print(e)
@dataclasses.dataclass(frozen=True)
class F: x: int; y: int = 0
f = F(1); print(hash(f) == hash(F(1, 0)), {f: 1}[F(1)], f)
try: f.x = 3
except dataclasses.FrozenInstanceError as e: print(type(e).__name__, e)
class Shape(abc.ABC):
    @abc.abstractmethod
    def area(self) -> float: ...
    @property
    @abc.abstractmethod
    def n(self): ...
try: Shape()
except TypeError as e: print(e)
class NT(t.NamedTuple): a: int; b: str = "q"
n = NT(1); print(n, n._replace(b="z"), n._asdict(), NT._fields, NT._make([4, 5]), *n, n == (1, "q"))
cp = c.ChainMap({"a": 1}, {"a": 2, "b": 3}); print(cp["a"], cp["b"], dict(cp), len(cp))
od = c.OrderedDict(a=1, b=2); od.move_to_end("a"); print(od, od.popitem(last=False), c.Counter("hello").most_common(2), c.Counter(a=3) - c.Counter(a=1, b=2), c.Counter("ab") + c.Counter("b"))
print([list(g) for k, g in it.groupby([1, 1, 2, 3, 3], key=lambda v: v % 2)], list(it.batched("abcde", 2)), list(it.pairwise([1, 2, 3])), list(it.accumulate([3, 1, 2], max)), list(it.zip_longest("ab", "c", fillvalue="-")), list(it.chain.from_iterable([[1], [2, 3]])))
@ft.total_ordering
class V:
    def __init__(s, v): s.v = v
    def __eq__(s, o): return s.v == o.v
    def __lt__(s, o): return s.v < o.v
print(V(1) <= V(1), V(2) >= V(3), max(V(1), V(5)).v)
print(statistics.mean([1, 2, 3, 4]), statistics.median([3, 1, 2]), round(statistics.stdev([1, 2, 3, 4]), 4), bisect.insort(l := [1, 4], 2), l, bisect.bisect([1, 2, 2, 3], 2))
print(textwrap.shorten("hello big world out there", 15), textwrap.dedent("  a\n    b"), string.capwords("a bc d"), string.ascii_lowercase[:3], operator.itemgetter(1, 0)("ab"), operator.attrgetter("v")(V(3)), operator.methodcaller("upper")("a"))
print(dt.timedelta(days=1, seconds=3661), dt.datetime(2024, 2, 29, 12) + dt.timedelta(days=366), dt.date(2024, 1, 31).strftime("%d.%m.%y %a"), (dt.date(2024, 3, 1) - dt.date(2024, 2, 1)).days, dt.datetime.fromisoformat("2024-01-02T03:04:05").isoformat(" "), dt.timedelta(hours=25).total_seconds())
print(json.dumps({"b": [1, 2.5, None, True], "a": {"x": "é\n"}}, sort_keys=True, indent=2), json.loads('{"a": [1, 2e3, "\\u00e9"]}'), json.dumps([1, 2], separators=(",", ":")))
try: json.loads("{'a': 1}")
except json.JSONDecodeError as e: print(e, e.pos, e.lineno)
print(re.sub(r"(\w+) (\w+)", r"\2 \1", "ab cd"), re.findall(r"\d+", "a1b22"), re.split(r"[,;]\s*", "a, b;c"), re.fullmatch(r"(?P<x>\d)(?P<y>\w)?", "1").groupdict(), re.sub("a", lambda m: m[0].upper() * 2, "banana", count=2))
