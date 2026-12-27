def t(f, *a, **k):
    try:
        print(f(*a, **k))
    except Exception as e:
        print(type(e).__name__, "|", e)
def f(a, b): pass
def g(a, b, c=1, *, d): pass
def h(): pass
def p(a, /, b): pass
def k(*, x, y): pass
def v(a, *r): pass
t(f); t(f, 1); t(f, 1, 2, 3); t(f, 1, a=1); t(f, 1, 2, c=3); t(f, b=1)
t(g, 1, 2); t(g, 1); t(g, 1, 2, 3, 4, d=1); t(g); t(g, 1, 2, 3, 4)
t(h, 1); t(h, x=1); t(h, 1, 2)
t(p, a=1, b=2); t(p, 1); t(p)
t(k); t(k, x=1); t(k, 1); t(k, x=1, y=2, z=3)
t(v)
class C:
    def m(self, a): pass
    def n(self): pass
t(C().m); t(C().m, 1, 2); t(C().n, 1); t(C, 5); t(C.m)
t(lambda a: a); t(5); t(None); t("a", 1)
t(lambda: f(*5)); t(lambda: f(**5)); t(lambda: f(**{1: 2})); t(lambda: f(1, **{"a": 1}))
t(print, foo=1); t(len); t(len, 1, 2); t(int, 1, 2, 3); t(isinstance, 1); t(isinstance, 1, 5); t(str, 1, 2, 3, 4)
def seven(a, b, c, d): pass
t(seven); t(seven, 1)
