# Statements and scopes that AI-written plugins use
import random, re, time
from typing import Optional, Dict, List, Union, Callable, Any, ClassVar, Final, Literal, TypedDict, Protocol, TypeVar, Generic, cast, TYPE_CHECKING, overload
if TYPE_CHECKING: from os import nothing
T = TypeVar("T")
class Stack(Generic[T]):
    MAX: ClassVar[int] = 3
    def __init__(self) -> None: self._i: List[T] = []
    def push(self, x: T) -> "Stack[T]": self._i.append(x); return self
    def __len__(self) -> int: return len(self._i)
    def __getitem__(self, k): return self._i[k]
    def __iter__(self): return iter(self._i)
    def __bool__(self): return bool(self._i)
    def __contains__(self, x): return x in self._i
    def __repr__(self): return f"{type(self).__name__}({self._i!r})"
s = Stack[int]().push(1).push(2); print(s, len(s), s[-1], s[0:1], 2 in s, bool(Stack()), list(s), max(s), Stack.MAX)
class Cfg(TypedDict, total=False): hp: int; name: str
c: Cfg = {"hp": 5}; print(c, cast(int, "a"), Optional[int], Union[int, str], List[int], int | None, dict[str, list[int]], Literal["a"])
class HasHp(Protocol):
    hp: int
def show(p: HasHp, /, *, k: Callable[[int], str] = str) -> Optional[str]: return k(p.hp)
class PP: hp = 7
print(show(PP()), show.__name__, show.__doc__, show.__defaults__)
type Vec = tuple[float, float]
def first[T](x: list[T]) -> T: return x[0]
class Box[T]:
    def __init__(self, v: T): self.v = v
print(first([3]), Box(4).v)
def deco(times, *, tag="t"):
    def wrap(f):
        import functools
        @functools.wraps(f)
        def inner(*a, **k): return [f"{tag}:{f(*a, **k)}"] * times
        inner.calls = 0; return inner
    return wrap
@deco(2, tag="z")
def hi(n="x"): "doc hi"; return "hi " + n
print(hi(), hi(n="q"), hi.__name__, hi.__doc__, hi.calls, hi.__wrapped__("w"))
class Reg:
    items = {}
    @classmethod
    def add(cls, name):
        def w(k): cls.items[name] = k; return k
        return w
    @staticmethod
    def make(name, *a): return Reg.items[name](*a)
@Reg.add("knife")
class Knife:
    dmg = 50
    def __init__(self, extra=0): self.dmg += extra
print(Reg.make("knife", 5).dmg, Knife.dmg, sorted(Reg.items))
class Temp:
    def __init__(self): self._c = 0.0
    @property
    def f(self): "deg"; return self._c * 9 / 5 + 32
    @f.setter
    def f(self, v): self._c = (v - 32) * 5 / 9
    @f.deleter
    def f(self): self._c = None
t = Temp(); t.f = 212; print(t._c, t.f, Temp.f.__doc__); del t.f; print(t._c)
try: Temp().g
except AttributeError as e: print(e)
class Ro:
    @property
    def x(self): return 1
try: Ro().x = 2
except AttributeError as e: print(e)
x = 10
def scope():
    try: print(x)
    except UnboundLocalError as e: print(e)
    x = 1
scope()
class K:
    y = 5; ys = [y for _ in range(2)] if False else [y] * 2
    def m(self):
        try: return y
        except NameError as e: return str(e)
print(K().m(), K.ys)
print([(i, j) for i in range(3) if i for j in range(i)], {k: v for k, v in zip("ab", range(2))}, {len(w) for w in ("a", "bb", "cc")}, sum(i * i for i in range(4)))
if (m := re.match(r"(\d+)", "42abc")) and (n := int(m.group(1))) > 40: print(n, m.span(), m.end())
while True:
    try: raise RuntimeError("once")
    except (ValueError, RuntimeError) as err: msg = str(err); break
    finally: print("fin")
else: print("no")
print(msg, "err" in globals() if False else "gone")
for i in range(5):
    if i == 3: break
else: print("nobreak")
for i in []: pass
else: print("else", i)
def many() -> tuple[int, str]: return 1, "a"
n, w = many(); print(n, w); lst = [3, 1, 2]; lst.sort(key=lambda v: -v); print(lst, lst.sort()); d = {}
d.setdefault("k", []).append(1); d["z"] = d.get("z", 0) + 1; print(d, d.pop("none", "dflt"), list(d.items())[0], "k" in d, next(iter(d)))
try: 
    for k in d: d[k + "x"] = 1
except RuntimeError as e: print(e)
assert 1, "fine"
try: assert 0, f"bad {n}"
except AssertionError as e: print(repr(e))
print("a" "b" f"{n}" 'c', r"\n", b"\x41", """multi
line""", 'it''s', "tab\there", "\u00e9\x41\101")
print(*[1, 2], sep="", end=""); print(); print("%s" % (1,), "%s %s" % ("a", [1]), "%%" % ()); print("x".join(map(str, range(3))), str(b"a"), repr("a'b"), repr('a"b\'c'))
class Money(int):
    def __add__(self, o): return Money(int(self) + int(o))
    __radd__ = __add__
    def __str__(self): return f"${int(self):,}"
print(Money(1500) + 5, sum([Money(1), Money(2)]), repr(Money(3)), f"{Money(4)}", Money(3) * 2, type(Money(1) + 1).__name__)
class DD(dict):
    def __missing__(self, k): self[k] = v = k * 2; return v
    def __getattr__(self, n):
        try: return self[n]
        except KeyError: raise AttributeError(n) from None
d = DD(a=1); print(d["b"], d, d.a, isinstance(d, dict), d.get("q"), len(d))
class LL(list):
    def append(self, x): super().append(x); return self
print(LL([1]).append(2).append(3)[1:], LL([1]) == [1], type(LL([1])[:]).__name__)
print(int(3.99), int(-3.99), round(3.14159, 3), 7 // 2, 7 % 3, 2 ** 10, -7 // 2, 1e3, int("-5"), float("1e3"), str(1.0), 100000000000000000000, 1_0.5, 0.1 * 3, 1 / 3)
def rec(n): return 1 if n < 2 else n * rec(n - 1)
print(rec(30), rec(5)); 
def deep(n): return 0 if n == 0 else 1 + deep(n - 1)
print(deep(900))
try: deep(10 ** 6)
except RecursionError as e: print("RecursionError", str(e)[:32])
class Node:
    def __init__(self, v, *kids): self.v, self.kids = v, kids
    def walk(self):
        yield self.v
        for k in self.kids: yield from k.walk()
print([*Node(1, Node(2, Node(3)), Node(4)).walk()]); a = [1]; a.append(a); print(a); dd = {}; dd["d"] = dd; print(dd)
