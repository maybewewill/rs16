def f(a, b=2, *args, c, d=4, **kw):
    return a, b, args, c, d, kw
print(f(1, c=3), f(1, 5, 6, 7, c=3, z=9), f(*[1, 2], **{"c": 3, "q": 1}), f(*(1,), c=1, *[2, 3]))
def g(a, /, b, *, c=0): return a, b, c
print(g(1, 2), g(1, b=2, c=3))
def h(x, l=[]):
    l.append(x)
    return l
print(h(1), h(2), h(3, []))
def outer(*a, **k): return f(*a, **k)
print(outer(1, 2, c=3))
print((lambda *a, **k: (a, k))(1, 2, x=3), (lambda: None)(), (lambda x=5: x)())
def r(): pass
print(r(), r.__name__, f.__name__, (lambda: 0).__name__)
def d(x):
    """Doc text."""
    return x
print(d.__doc__, d.__defaults__, f.__defaults__, f.__kwdefaults__)
d.count = 5; print(d.count, hasattr(d, "nope"), getattr(d, "nope", None))
def many(a, b, c, d, e, f, g, h): return a + h
print(many(1, 2, 3, 4, 5, 6, 7, 8), many(*range(8)), many(**dict(zip("abcdefgh", range(8)))))
def fact(n): return 1 if n < 2 else n * fact(n - 1)
print(fact(20), fact(25))
def compose(*fs):
    def run(x):
        for f in fs: x = f(x)
        return x
    return run
print(compose(str, len)(12345), compose()(1))
