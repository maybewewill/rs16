print([x * x for x in range(5) if x % 2], [(x, y) for x in range(2) for y in "ab"], [[y for y in range(x)] for x in range(3)])
print({x % 3 for x in range(9)}, {x: x * 2 for x in range(3)}, [x if x else "zero" for x in range(2)])
m = [[1, 2], [3, 4]]
print([x for row in m for x in row], [list(r) for r in zip(*m)], [a + b for a, b in m])
print([y for x in range(3) if (y := x + 1) > 1], sum(x for x in range(5)), max((len(w), w) for w in ["a", "bcd"]))
x = "outer"
print([x for x in range(2)], x)
print({k: [v for v in range(k)] for k in range(3)}, [f(3) for f in [lambda n: n + 1, str]])
def f(n):
    k = 10
    return [i + k + n for i in range(3) if i != n]
print(f(1))
print([i for i in range(10) if i > 2 if i < 6], [*map(str, range(3))], [(i, j) for i in range(3) for j in range(i)])
