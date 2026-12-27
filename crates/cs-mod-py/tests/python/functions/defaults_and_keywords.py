def f(a, b=2, *args, c=3, d, **kw): return a, b, args, c, d, kw
print(f(1, d=4), f(1, 5, 6, 7, d=4, e=8), f(*[1, 2, 3], **{"d": 0}), f(d=1, a=2)); 
def g(a, /, b, *, c): return a, b, c
print(g(1, 2, c=3), g(1, b=2, c=3)); 
def h(*a, **k): return a, k
print(h(), h(1, *[2, 3], 4, *(5,), x=1, **{"y": 2}, z=3), h(**{}), h(*"ab")); d = {"a": 1}; h(**d)["a" if False else 1]["a"] = 5; print(d)
def swap(a, b): return b, a
print(swap(*swap(1, 2)), swap(b=1, a=2)); print((lambda x, y=2, *z, k=5: (x, y, z, k))(1, 3, 4, k=6), (lambda: None)(), (lambda *a: a)(1, 2))
