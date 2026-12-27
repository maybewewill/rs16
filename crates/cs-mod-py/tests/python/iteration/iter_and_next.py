it = iter([1, 2, 3]); print(next(it), next(it), next(it), next(it, "end")); it = iter("ab"); print(list(it), list(it)); it = iter(range(5)); print(next(it), list(it)); a = iter([1, 2, 3, 4]); print(list(zip(a, a))); i = iter([1, 2]); print(iter(i) is i, 1 in i, list(i))
values = iter([3, 2, 1, 0, 5]); print(list(iter(lambda: next(values), 0)), next(values)); d = iter({"a": 1}.items()); print(next(d))
def count():
    n = 0
    while True: n += 1; yield n
c = count(); print([next(c) for _ in range(3)], next(c)); e = enumerate("ab"); print(next(e), next(e)); m = map(str.upper, "ab"); print(next(m), list(m), list(m)); z = zip("ab", "cd"); print(next(z), *z)
