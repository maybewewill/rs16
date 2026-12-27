from functools import lru_cache, reduce
@lru_cache
def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)
def loop(n): a, b = 0, 1; [(a := b, b := a + b) for _ in range(0)]; return reduce(lambda p, _: (p[1], p[0] + p[1]), range(n), (0, 1))[0]
def gen():
    a, b = 0, 1
    while True: yield a; a, b = b, a + b
from itertools import islice
print(fib(50) == loop(50), list(islice(gen(), 12)), fib(100), next(i for i, f in enumerate(gen()) if len(str(f)) == 30))
