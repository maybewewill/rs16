import functools
def log(f):
    @functools.wraps(f)
    def inner(*a, **k): print("call", f.__name__, a, k); return f(*a, **k)
    return inner
def times(n):
    def deco(f):
        def inner(*a): return [f(*a) for _ in range(n)]
        return inner
    return deco
@log
@times(2)
def add(a, b): return a + b
print(add(1, 2), add.__name__)
@log
def doc(): "Some text."
print(doc(), doc.__doc__, doc.__name__, doc.__wrapped__ is not doc)
class Count:
    def __init__(self, f): self.f, self.n = f, 0
    def __call__(self, *a): self.n += 1; return self.f(*a)
@Count
def hi(x): return x
hi(1); hi(2); print(hi.n)
reg = {}
def command(name, **kw):
    def deco(f): reg[name] = (f, kw); return f
    return deco
@command("say", level=2)
def say(t): return t.upper()
@command("add")
def plus(a, b=1): return a + b
print(sorted(reg), reg["say"][0]("hi"), reg["say"][1], reg["add"][0](1))
class T:
    def deco(f): return lambda self: "<" + f(self) + ">"
    @deco
    def name(self): return "t"
print(T().name())
def both(cls): cls.extra = 5; return cls
@both
class E: pass
print(E.extra, (lambda f: f)(5))
