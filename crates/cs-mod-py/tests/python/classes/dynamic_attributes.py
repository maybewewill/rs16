class Dot(dict):
    def __getattr__(self, k):
        try: return self[k]
        except KeyError: raise AttributeError(k) from None
    def __setattr__(self, k, v): self[k] = v
    def __delattr__(self, k): del self[k]
d = Dot(a=1); d.b = 2; print(d.a, d["b"], d, hasattr(d, "zz"), getattr(d, "q", 0), len(d)); del d.a; print(d)
class Proxy:
    def __init__(self, o): object.__setattr__(self, "_o", o)
    def __getattr__(self, n): print("get", n); return getattr(self._o, n)
    def __setattr__(self, n, v): print("set", n); setattr(self._o, n, v)
class T: x = 1
t = T(); p = Proxy(t); p.x = 5; print(p.x, t.x); 
class Auto:
    def __getattr__(self, n):
        if n.startswith("get_"): return lambda: n[4:]
        raise AttributeError(f"no {n}")
print(Auto().get_name(), hasattr(Auto(), "x")); 
try: Auto().x
except AttributeError as e: print(e)
class S:
    __slots__ = ("a", "b")
    def __init__(self): self.a = 1
s = S(); s.b = 2; print(s.a, s.b, hasattr(s, "__dict__"))
for f in (lambda: setattr(s, "c", 1), lambda: s.c):
    try: f()
    except AttributeError as e: print(e)
for n in ("upper", "nothing"): print(getattr("abc", n, None) is not None, end=" ")
print([n for n in dir(t) if not n.startswith("_")], "append" in dir([]), "x" in dir(T))
