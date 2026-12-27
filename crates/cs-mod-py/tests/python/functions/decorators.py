def twice(f):
    def run(*a, **k):
        return f(*a, **k) * 2
    return run
def times(n):
    def deco(f):
        def run(*a): return f(*a) * n
        run.__name__ = f.__name__
        return run
    return deco
@twice
def a(x): return x + 1
@times(3)
@twice
def b(x): return x
print(a(1), b(2), b.__name__, a.__name__)
registry = {}
def register(name):
    def deco(f):
        registry[name] = f
        return f
    return deco
@register("hi")
def hello(): return "hello"
print(registry["hi"](), hello(), list(registry))
def memo(f):
    seen = {}
    def run(n):
        if n not in seen: seen[n] = f(n)
        return seen[n]
    return run
@memo
def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)
print(fib(60))
@lambda f: f()
def now(): return 42
print(now)
def deco(cls):
    cls.extra = 1
    return cls
@deco
class K: pass
print(K.extra, K().extra)
def order(n):
    print("make", n)
    def d(f):
        print("apply", n)
        return f
    return d
@order(1)
@order(2)
def z(): pass
