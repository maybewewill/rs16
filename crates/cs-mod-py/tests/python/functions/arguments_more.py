def f(a, b=2, *args, c, d=4, **kw): return a, b, args, c, d, kw
print(f(1, c=3), f(1, 2, 3, 4, c=5, e=6), f(*[1, 2], **{"c": 3, "z": 1}), f(1, *(2, 3), c=1, **{"d": 0}))
def g(a, /, b, *, c): return a, b, c
print(g(1, 2, c=3), g(1, b=2, c=3))
def h(l=[]): l.append(len(l)); return l
print(h(), h(), h([9]))
bad = [lambda: f(), lambda: f(1), lambda: g(a=1, b=2, c=3), lambda: g(1, 2, 3), lambda: f(1, a=2, c=1), lambda: h(1, 2), lambda: h(x=1), lambda: f(1, **{"c": 1}, c=2), lambda: g(1), lambda: (lambda x, y: x)(1), lambda: (lambda: 0)(1), lambda: f(*5), lambda: f(**5), lambda: f(1, c=1, **{5: 1}), lambda: len(), lambda: len(1, 2), lambda: print(foo=1), lambda: 5()]
for b in bad:
    try: print(b())
    except TypeError as e: print(e)
print((lambda *a, **k: (a, k))(1, 2, x=3), (lambda x, *, y=2: x + y)(1), f.__name__, (lambda: 0).__name__, f.__defaults__)
