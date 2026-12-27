class T:
    def __init__(self, c): self._c = c
    @property
    def f(self):
        """Fahrenheit."""
        return self._c * 9 / 5 + 32
    @f.setter
    def f(self, v):
        if v < -459: raise ValueError("too cold")
        self._c = (v - 32) * 5 / 9
    @f.deleter
    def f(self): print("gone"); self._c = None
    @property
    def c(self): return self._c
t = T(100); print(t.f, t.c); t.f = 32; print(t.c); t.f += 18; print(t.c)
try:
    t.c = 5
except AttributeError as e:
    print(e)
try:
    del t.c
except AttributeError as e:
    print(e)
try:
    t.f = -1000
except ValueError as e:
    print(e)
print(T.f.__doc__, type(T.f).__name__); del t.f; print(t.c)
class U(T):
    @property
    def c(self): return super().c + 1
    @T.f.setter
    def f(self, v): self._c = v
u = U(1); print(u.c); u.f = 5; print(u._c, u.f)
class W:
    x = property(lambda s: 5)
    y = property(fset=lambda s, v: print("set", v))
w = W(); print(w.x); w.y = 3
try:
    w.y
except AttributeError as e:
    print(e)
class Z:
    @property
    def bad(self): return self.nothing
try:
    Z().bad
except AttributeError as e:
    print(e)
print(hasattr(Z(), "bad"))
