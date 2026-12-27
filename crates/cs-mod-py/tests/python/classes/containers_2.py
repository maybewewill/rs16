class Deck:
    def __init__(self, *c): self.c = list(c)
    def __len__(self): return len(self.c)
    def __getitem__(self, i): return Deck(*self.c[i]) if isinstance(i, slice) else self.c[i]
    def __setitem__(self, i, v): self.c[i] = v
    def __delitem__(self, i): del self.c[i]
    def __contains__(self, x): return x in self.c
    def __iter__(self): return iter(self.c)
    def __reversed__(self): return reversed(self.c)
    def __bool__(self): return bool(self.c)
    def __add__(self, o): return Deck(*self.c, *o.c)
    def __iadd__(self, o): self.c.append(o); return self
    def __repr__(self): return f"Deck{self.c}"
d = Deck(1, 2, 3); d[0] = 9; d += 4; print(len(d), d[0], d[-1], d[1:3], 3 in d, 7 in d, list(d), list(reversed(d)), bool(d), bool(Deck()), d + d, [x for x in d], sum(d), max(d), sorted(d), tuple(d), set(d) == {9, 2, 3, 4}, *d); del d[0]; a, *b = d; print(d, a, b, dict(enumerate(d)), list(zip(d, d)), "".join(map(str, d)))
class Old:
    def __getitem__(self, i):
        if i > 3: raise IndexError
        return i * 10
print(list(Old()), 20 in Old(), 25 in Old(), list(iter(Old())), [x for x in Old()], max(Old()))
def t(f):
    try: print(f())
    except Exception as e: print(type(e).__name__, "|", e)
class N: pass
t(lambda: len(N())); t(lambda: N()[0]); t(lambda: iter(N())); t(lambda: 1 in N()); t(lambda: N() + 1); t(lambda: N()()); t(lambda: -N()); t(lambda: abs(N())); t(lambda: int(N())); t(lambda: [][N()]); t(lambda: next(N())); t(lambda: N().x); t(lambda: reversed(N())); t(lambda: round(N())); t(lambda: list(N())); t(lambda: N() < N())
def bad():
    n = N(); n[0] = 1
def bad2():
    n = N(); del n[0]
def bad3():
    with N(): pass
t(bad); t(bad2); t(bad3)
