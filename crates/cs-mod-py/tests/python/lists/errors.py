def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: [1][5])
t(lambda: (1,)[5])
t(lambda: [1]["a"])
t(lambda: [].pop())
t(lambda: [1].pop(5))
t(lambda: [1].index(5))
t(lambda: [1].remove(5))
t(lambda: [1].foo)
t(lambda: [1, "a"].sort())
t(lambda: sorted([1, None]))
t(lambda: [1].append())
t(lambda: [1].append(1, 2))
t(lambda: list(5))
t(lambda: max([]))
t(lambda: min())
t(lambda: sum(["a"]))
t(lambda: sum(5))
t(lambda: len(5))
t(lambda: [1] + (2,))
t(lambda: [1] * [2])
t(lambda: 5 in 5)
t(lambda: 5[0])
t(lambda: None[0])
t(lambda: None.x)
t(lambda: (1).append(2))
t(lambda: [1]())
t(lambda: {}[[]])
t(lambda: {[1]: 2})
t(lambda: {[1]})
t(lambda: max(1))
t(lambda: max([1, "a"]))
t(lambda: sorted(5))
t(lambda: sorted([1], foo=1))
def unpack():
    a, b = [1]
t(unpack)
def unpack():
    a, b = [1, 2, 3]
t(unpack)
def unpack():
    a, *b, c = [1]
t(unpack)
def unpack():
    a, b = 5
t(unpack)
def setitem():
    (1, 2)[0] = 5
t(setitem)
def setitem():
    x = 5
    x[0] = 5
t(setitem)
def setitem():
    x = 5
    x.y = 5
t(setitem)
