def side(x):
    print("side", x, end="; ")
    return x
print([side(1), side(2)], {side("k"): side("v")}, side(3) + side(4) * side(5))
d = {}
d[side("key")] = side("value"); print(d)
side(1) and side(0) or side(9); print()
a, b = side(1), side(2); print()
f = lambda *a, **k: None
f(side(1), *[side(2)], x=side(3)); print()
print(side(1) if side(0) else side(2))
print(side(1) < side(5) < side(3) < side(9))
l = [1, 2, 3]
i = 0
i, l[i] = 2, 9; print(i, l)
