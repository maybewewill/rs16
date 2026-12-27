from functools import wraps
def log(f):
    @wraps(f)
    def w(*a, **k): print("call", f.__name__, a, k); r = f(*a, **k); print("->", r); return r
    return w
def times(n):
    def deco(f):
        def w(*a): return [f(*a) for _ in range(n)]
        return w
    return deco
@log
def add(a, b=1):
    "Adds."
    return a + b
add(1); add(1, b=5); print(add.__name__, add.__doc__, add.__wrapped__(1, 1))
@times(2)
@log
def hi(x): return x.upper()
print(hi("a")); registry = {}
def command(name, **options):
    def deco(f): registry[name] = (f, options); return f
    return deco
@command("give", admin=True)
def give(who, what="ak47"): return f"{who} gets {what}"
f, o = registry["give"]; print(f("bob"), o, give("al", "m4")); 
class Count:
    def __init__(self, f): self.f, self.n = f, 0
    def __call__(self, *a): self.n += 1; return self.f(*a)
@Count
def sq(x): return x * x
print(sq(2), sq(3), sq.n)
class Reg:
    all = []
    @classmethod
    def add(cls, c): cls.all.append(c.__name__); return c
@Reg.add
class A: pass
print(Reg.all, A.__name__)
