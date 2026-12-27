from functools import *
print(reduce(lambda a, b: a + b, [1, 2, 3]), reduce(lambda a, b: a * b, [], 1), partial(int, base=2)("101"), partial(max, 5)(1, 9), sorted([3, 1, 2], key=cmp_to_key(lambda a, b: b - a))); calls = []
@lru_cache(maxsize=None)
def slow(n): calls.append(n); return n * 2
print(slow(1), slow(1), slow(2), calls, slow.cache_info()); slow.cache_clear(); slow(1); print(calls)
@cache
def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)
print(fib(80)); p = partial(print, "a", sep="-"); p("b"); print(p.args, p.keywords, p.func is print)
@singledispatch
def show(x): return "any"
@show.register(int)
def _(x): return "int"
@show.register(list)
def _(x): return "list"
print(show(1), show([1]), show("a"), show(True))
class A:
    @cached_property
    def v(self): print("once"); return 5
    @partialmethod
    def bad(self): pass
    def add(self, a, b): return a + b
    add5 = partialmethod(add, 5)
a = A(); print(a.v, a.v, a.add5(1))
try: reduce(lambda a, b: a, [])
except TypeError as e: print(e)
@total_ordering
class V:
    def __init__(self, n): self.n = n
    def __eq__(self, o): return self.n == o.n
    def __lt__(self, o): return self.n < o.n
print(V(1) <= V(1), V(2) > V(1), V(1) >= V(2))
