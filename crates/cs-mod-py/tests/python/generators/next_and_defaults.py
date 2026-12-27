def three(): yield 1; yield 2; yield 3
g = three(); print(next(g), next(g), next(g), next(g, "none"))
try: next(g)
except StopIteration as e: print("StopIteration", e.value, e.args)
g = (x * 2 for x in range(3)); print(next(g), next(g), list(g), next(g, None), next(iter("abc")), next(reversed([1, 2])), next(enumerate("a")), next(zip([1], [2])), next(map(str, [5])), next(filter(None, [0, 7])), next(iter({"k": 1})), next(iter({9})))
for f in (lambda: next([1]), lambda: next(5), lambda: next(), lambda: next(three), lambda: next(g, 1, 2), lambda: iter(5), lambda: iter(5, 6)):
    try: print(f())
    except TypeError as e: print(e)
def first(it, default=None): return next(iter(it), default)
print(first([]), first([4, 5]), first(three()), first("", "-"))
