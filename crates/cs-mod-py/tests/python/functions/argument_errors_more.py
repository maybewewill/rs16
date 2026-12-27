def f(a, b=2): pass
def g(a, b, c): pass
def h(*, k): pass
def p(a, /): pass
def n(): pass
class C:
    def m(self, x): pass
    @staticmethod
    def s(x): pass
    @classmethod
    def c(cls, x): pass
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: f()); t(lambda: f(1, 2, 3)); t(lambda: f(1, a=2)); t(lambda: f(1, z=2)); t(lambda: g()); t(lambda: g(1)); t(lambda: g(1, 2, 3, 4)); t(lambda: h()); t(lambda: h(1)); t(lambda: h(1, k=1)); t(lambda: p(a=1)); t(lambda: n(1)); t(lambda: n(x=1)); t(lambda: C().m()); t(lambda: C().m(1, 2)); t(lambda: C.m(1)); t(lambda: C.s()); t(lambda: C.c()); t(lambda: C(1)); t(lambda: (lambda x: x)()); t(lambda: f(**{"a": 1, "q": 2})); t(lambda: f(*1)); t(lambda: f(**1)); t(lambda: f(1, **{1: 2})); t(lambda: f(**{"a": 1}, a=2) if False else "x"); t(lambda: None()); t(lambda: "a"()); t(lambda: C().nope()); t(lambda: C.nope)
