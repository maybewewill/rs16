class Grid:
    def __init__(self, w, h): self.w, self.h, self.d = w, h, {}
    def __getitem__(self, k): return self.d.get(k, ".") if isinstance(k, tuple) else [self[x, k] for x in range(self.w)][k if isinstance(k, slice) else slice(None)]
    def __setitem__(self, k, v): self.d[k] = v
    def __delitem__(self, k): del self.d[k]
    def __len__(self): return self.w * self.h
    def __iter__(self): return ("".join(self[y]) for y in range(self.h))
    def __contains__(self, v): return v in self.d.values()
    def __reversed__(self): return iter(list(self)[::-1])
    def __str__(self): return "/".join(self)
g = Grid(3, 2); g[1, 1] = "x"; g[0, 0] = "o"; print(g, len(g), "x" in g, "y" in g, list(reversed(g)), g[1], bool(Grid(0, 0))); del g[1, 1]; print(g)
class Lazy:
    def __getitem__(self, i):
        if isinstance(i, slice): return (i.start, i.stop, i.step)
        if i >= 3: raise IndexError(i)
        return i * i
l = Lazy(); print(list(l), 4 in l, l[1:2], l[::3], l[:], tuple(l), [x for x in l]); a, b, c = l; print(a, b, c)
class Default(dict):
    def __missing__(self, k): self[k] = v = len(self); return v
d = Default(); print(d["a"], d["b"], d["a"], d, d.get("z"), "z" in d)
class Words(list):
    def longest(self): return max(self, key=len, default=None)
    def __getitem__(self, i): r = super().__getitem__(i); return Words(r) if isinstance(i, slice) else r
w = Words(["a", "bbb", "cc"]); w.append("dddd"); print(w.longest(), w[1:3].longest(), type(w[:1]).__name__, len(w), w + ["e"], Words().longest(), w == ["a", "bbb", "cc", "dddd"], isinstance(w, list))
class U(str):
    def shout(self): return self.upper() + "!"
u = U("hey"); print(u.shout(), u + "x", type(u + "x").__name__, len(u), u == "hey", {u: 1}["hey"], u[0])
class Pair(tuple):
    def __new__(cls, a, b): return super().__new__(cls, (a, b))
    @property
    def total(self): return sum(self)
p = Pair(1, 2); print(p, p.total, p[0], p == (1, 2), len(p)); 
class I(int):
    def __repr__(self): return f"I({int(self)})"
print(I(5), I(5) + 1, repr(I(2)), [I(1)], I(3) == 3, str(I(4)))
