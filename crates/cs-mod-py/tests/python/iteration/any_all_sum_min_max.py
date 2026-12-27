print(any([]), all([]), any([0, 1]), all([1, 0]), any(x > 2 for x in [1, 2, 3]), all(x > 0 for x in [1, 2]), sum([]), sum([0.1] * 3), sum([[1], [2]], []), sum([1.5, 2]), min("abc"), max(["a", "bb"], key=len), min([], default="none"), max(3, 1, key=lambda x: -x), min({"b": 1, "a": 2}), max([1, 2], [1, 3]), max("a", "b"), sum(x for x in (1, 2)), sum([True, True]))
log = []
def check(x): log.append(x); return x > 1
print(any(check(x) for x in [1, 2, 3]), log)
