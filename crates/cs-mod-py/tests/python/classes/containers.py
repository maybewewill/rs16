class Bag:
    def __init__(self, *items): self.items = list(items)
    def __len__(self): return len(self.items)
    def __getitem__(self, i): print("get", i); return self.items[i]
    def __setitem__(self, i, v): print("set", i, v); self.items[i] = v
    def __delitem__(self, i): print("del", i); del self.items[i]
    def __contains__(self, x): print("in", x); return x in self.items
    def __iter__(self): return iter(self.items)
    def __reversed__(self): return reversed(self.items)
    def __call__(self, *a, **k): return a, k
b = Bag(1, 2, 3)
print(len(b), b[0], b[-1], b[0:2], 2 in b, 9 not in b, list(b), [x for x in b], list(reversed(b)), b(1, k=2))
b[0] = 5; del b[1]; b[0] += 1; print(b.items, bool(b), bool(Bag()), sum(b), max(b), sorted(b, reverse=True))
b[1, 2:3] if False else None
class Grid:
    def __getitem__(self, key): return key
g = Grid(); print(g[1, 2], g[1:2], g[::2], g[1:2, 3], g["a"], g[...], g[(1, 2)])
class Seq:
    def __getitem__(self, i):
        if i >= 3: raise IndexError("end")
        return i * 10
print(list(Seq()), [x for x in Seq()], 20 in Seq(), 5 in Seq(), list(zip(Seq(), "ab")))
class It:
    def __init__(self, n): self.n = n
    def __iter__(self): return self
    def __next__(self):
        if self.n == 0: raise StopIteration
        self.n -= 1
        return self.n
print(list(It(3)), sum(It(4)), 2 in It(5), next(It(1)), next(It(0), "none"), max(It(3)), dict(enumerate(It(2))), [*It(2)], "".join(map(str, It(3))))
a, *r = It(3); print(a, r)
for x in It(2): print(x)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
class N: pass
t(lambda: len(N())); t(lambda: N()[0]); t(lambda: iter(N())); t(lambda: 1 in N()); t(lambda: N()()); t(lambda: next(N()))
t(lambda: list(It)); t(lambda: next(It(0)))
class BadLen:
    def __len__(self): return -1
t(lambda: len(BadLen()))
class BadLen:
    def __len__(self): return "a"
t(lambda: len(BadLen()))
class BadIter:
    def __iter__(self): return 5
t(lambda: iter(BadIter()))
class BadStr:
    def __str__(self): return 5
    def __repr__(self): return None
t(lambda: str(BadStr())); t(lambda: repr(BadStr())); t(lambda: f"{BadStr()}")
class BadBool:
    def __bool__(self): return 5
t(lambda: bool(BadBool()))
def set_none():
    N()[0] = 1
t(set_none)
def del_none():
    del N()[0]
t(del_none)
