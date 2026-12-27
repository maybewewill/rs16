def up(n):
    i = 0
    while i < n: yield i; i += 1
print(list(up(3)), sum(up(5)), [x for x in up(3)], tuple(up(2)), max(up(4)), 2 in up(5), dict(zip("ab", up(9))), *up(3)); g = up(2); print(next(g), next(g), next(g, "end"), list(g)); a, b, c = up(3); print(a, b, c); first, *rest = up(4); print(first, rest); print(type(g).__name__, g.__name__, iter(g) is g, "".join(str(x) for x in up(4)), sorted(up(3), reverse=True), list(enumerate(up(2))), set(up(3)) == {0, 1, 2})
def none(): 
    return
    yield
print(list(none())); 
def early(l):
    for x in l:
        if x < 0: return
        yield x
print(list(early([1, 2, -1, 3])))
