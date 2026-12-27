def counter(start=0):
    n = start
    def up(by=1):
        nonlocal n
        n += by; return n
    def get(): return n
    return up, get
up, get = counter(5); up(); up(3); print(get(), counter()[1]()); 
def compose(*fs):
    def run(x):
        for f in fs: x = f(x)
        return x
    return run
print(compose(str, len, lambda n: n * 2)(12345)); 
def make():
    fs = {}
    for name in ("a", "b"):
        def f(name=name): return name * 2
        fs[name] = f
    return fs
print({k: f() for k, f in make().items()}); 
def curry(a): return lambda b: lambda c: (a, b, c)
print(curry(1)(2)(3)); 
def memo(f):
    seen = {}
    def inner(*a):
        if a not in seen: seen[a] = f(*a)
        return seen[a]
    inner.seen = seen; return inner
@memo
def sq(x): return x * x
sq(3); sq(3); sq(4); print(sq.seen, sq.__name__); f = sq; f.tag = "x"; print(sq.tag, hasattr(sq, "nothing"), callable(sq), callable(5))
