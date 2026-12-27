from functools import *
def add(a, b, c=0): return a + b + c
p = partial(add, 1, c=5); print(p(2), p(2, c=0), p.func is add, p.args, p.keywords, partial(p, 3)(), partial(int, base=2)("101"))
print(reduce(lambda a, b: a * b, [1, 2, 3, 4]), reduce(add, [], 7), reduce(max, [3, 9, 2]))
try:
    reduce(add, [])
except TypeError as e: print(e)
calls = []
@lru_cache(maxsize=2)
def sq(x): calls.append(x); return x * x
print(sq(1), sq(1), sq(2), sq(3), sq(1), calls, sq.cache_info(), sq.__name__); sq.cache_clear(); print(sq.cache_info())
@cache
def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)
print(fib(80), fib.cache_info().hits)
@lru_cache
def two(a, b=1): return a, b
print(two(1), two(1, 1), two(1, b=1), two.cache_info())
def deco(f):
    @wraps(f)
    def inner(*a): "inner doc"; return f(*a)
    return inner
@deco
def named(x):
    """Named doc."""
    return x
print(named.__name__, named.__doc__, named(3), named.__wrapped__(4))
print(sorted([3, 1, 2], key=cmp_to_key(lambda a, b: b - a)), sorted(["b", "a"], key=cmp_to_key(lambda a, b: (a > b) - (a < b))))
class C:
    n = 0
    @cached_property
    def v(self): self.n += 1; return self.n * 10
c = C(); print(c.v, c.v, c.n, vars(c)); del c.v; print(c.v)
@total_ordering
class T:
    def __init__(self, v): self.v = v
    def __eq__(self, o): return self.v == o.v
    def __lt__(self, o): return self.v < o.v
print(T(1) <= T(1), T(2) > T(1), T(1) >= T(2), T(1) < T(2), T(3) >= T(3))
@singledispatch
def show(x): return "object"
@show.register(int)
def _(x): return "int"
@show.register(list)
def _(x): return "list"
print(show(1), show([]), show("a"), show(True))
class M:
    def m(self, a, b): return a, b
    half = partialmethod(m, 1)
print(M().half(2))
