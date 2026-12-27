t = (1, "a", 2.5)
print(t, t[0], t[-1], t[1:], len(t), "a" in t, t + (3,), t * 2, t.index("a"), t.count(1))
print((1,), (), tuple("ab"), tuple([1]), 1, (1, 2) < (1, 3), (1, 2) == (1, 2), hash((1, 2)) == hash((1, 2)))
a, b, c = t; print(a, b, c)
print({(1, 2): "x"}[1, 2], max((1, 2), (1, 3)), sorted([(2, "a"), (1, "b")]))
def f(): return 1, 2
x, y = f(); print(x + y, f())
print(((1, 2), (3, 4))[1][0], tuple(x * 2 for x in range(3)), (*range(3), 9), not ())
for i, (a, b) in enumerate([(1, 2), (3, 4)], 1): print(i, a, b)
print((1, 2, 3)[::-1], type(()), (None,), ((),), (1, [2]))
u = (1, [2]); u[1].append(3); print(u)
try:
    u[1] += [4]
except TypeError as e:
    print(e, u)
try:
    hash((1, []))
except TypeError as e:
    print(e)
