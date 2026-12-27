def count(n):
    i = 0
    while i < n:
        yield i
        i += 1
    return "done"
print(list(count(3)), sum(count(5)), [x for x in count(2)], tuple(count(0)), max(count(4)), 3 in count(5), dict(zip("ab", count(9))))
g = count(2); print(next(g), next(g), next(g, "end"), next(g, "still"), type(g).__name__, g.__name__, iter(g) is g)
try:
    g = count(0); next(g)
except StopIteration as e:
    print("value", e.value)
def fib():
    a, b = 0, 1
    while True:
        yield a
        a, b = b, a + b
f = fib(); print([next(f) for _ in range(10)])
for x in fib():
    if x > 50: break
print(x)
e = (x * x for x in range(4)); print(next(e), list(e), list(e), type(e).__name__)
print(sum(x for x in range(10) if x % 2), ",".join(str(x) for x in range(3)), sorted((-x for x in range(3))), any(x == 2 for x in count(9)))
def pairs():
    for i in range(2):
        for j in "ab": yield i, j
print(list(pairs()), [i for i, _ in pairs()])
def show():
    print("start"); yield; print("middle"); yield; print("end")
for _ in show(): print("step")
def tree(t):
    if isinstance(t, list):
        for x in t: yield from tree(x)
    else: yield t
print(list(tree([1, [2, [3, 4]], 5])))
a, b, *c = count(5); print(a, b, c)
gens = [(lambda n: (n * i for i in range(3)))(n) for n in range(3)]; print([list(g) for g in gens])
lazy = (print("made", i) or i for i in range(3)); print("before"); next(lazy)
def nothing():
    return
    yield
print(list(nothing()), bool(nothing()))
