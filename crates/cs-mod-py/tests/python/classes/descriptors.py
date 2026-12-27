class Typed:
    def __init__(self, kind): self.kind = kind
    def __set_name__(self, owner, name): self.name = name
    def __get__(self, obj, cls): return self if obj is None else obj.__dict__[self.name]
    def __set__(self, obj, v):
        if not isinstance(v, self.kind): raise TypeError(f"{self.name}: {self.kind.__name__} wanted, not {type(v).__name__}")
        obj.__dict__[self.name] = v
class User:
    name = Typed(str); age = Typed(int)
    def __init__(self, name, age): self.name, self.age = name, age
u = User("al", 5); u.age += 1; print(u.name, u.age, vars(u), type(User.name).__name__)
try: User("al", "5")
except TypeError as e: print(e)
class Cached:
    def __init__(self, f): self.f = f
    def __get__(self, obj, cls):
        if obj is None: return self
        print("work"); v = obj.__dict__[self.f.__name__] = self.f(obj); return v
class Q:
    @Cached
    def big(self): return 42
q = Q(); print(q.big, q.big)
class Method:
    def __get__(self, obj, cls): return lambda *a: (obj.n, cls.__name__, a)
class W:
    m = Method(); n = 3
print(W().m(1, 2))
