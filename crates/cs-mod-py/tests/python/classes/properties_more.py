class Temp:
    def __init__(self, c): self.c = c
    @property
    def c(self): return self._c
    @c.setter
    def c(self, v):
        if v < -273: raise ValueError("too cold")
        self._c = v
    @c.deleter
    def c(self): print("gone"); self._c = 0
    @property
    def f(self): "Fahrenheit."; return self.c * 9 / 5 + 32
t = Temp(20); print(t.c, t.f); t.c += 5; print(t.c, t.f, vars(t)); del t.c; print(t.c, Temp.f.__doc__, isinstance(Temp.f, property))
for bad in (lambda: setattr(t, "c", -300), lambda: setattr(t, "f", 1), lambda: Temp(-999), lambda: delattr(t, "f")):
    try: bad()
    except (ValueError, AttributeError) as e: print(type(e).__name__, e)
class Hot(Temp):
    @property
    def c(self): return super().c + 100
    @c.setter
    def c(self, v): self._c = v
print(Hot(1).c, Hot(1).f); 
class Lazy:
    @property
    def data(self):
        if not hasattr(self, "_d"): print("load"); self._d = [1]
        return self._d
l = Lazy(); l.data.append(2); print(l.data)
class Err:
    @property
    def x(self): return self.nothing
try: Err().x
except AttributeError as e: print(e)
