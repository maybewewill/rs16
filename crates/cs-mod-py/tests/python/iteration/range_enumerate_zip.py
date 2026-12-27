print(list(range(3)), list(range(1, 10, 3)), list(range(5, 0, -2)), range(3), range(0, 10, 2), len(range(0, 10, 3)), 4 in range(0, 10, 2), 5 in range(0, 10, 2), range(10)[3], range(10)[-1], range(10)[2:5], list(reversed(range(3))), range(3) == range(0, 3, 1), sum(range(101)), range(5).index(3), range(5).count(9), list(range(0)), min(range(3, 6)), range(2, 8).start, range(2, 8).stop, range(2, 8).step)
print(list(enumerate("ab")), list(enumerate("ab", 5)), list(zip([1, 2], "ab")), list(zip([1, 2, 3], "ab")), list(zip()), list(zip([1])), dict(enumerate("ab")), [a * b for a, b in zip([1, 2], [3, 4])], list(map(lambda a, b: a + b, [1, 2], [3, 4])), list(map(str, [1, 2])), list(filter(None, [0, 1, "", "a"])), list(filter(lambda x: x > 1, [1, 2, 3])), list(reversed("abc")), list(reversed([1, 2])), list(map(int, "123")))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: range(1.5)); t(lambda: range("a")); t(lambda: range()); t(lambda: range(1, 2, 0)); t(lambda: list(zip([1], [1, 2], strict=True))); t(lambda: enumerate(5)); t(lambda: list(map(5, [1]))); t(lambda: reversed({1})); t(lambda: range(3)[5]); t(lambda: zip(5)); t(lambda: next(iter([]))); t(lambda: next([1])); t(lambda: list(map(lambda a: a, [1], [2])))
