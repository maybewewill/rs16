def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e, "|", repr(e))
t(lambda: {}["a"])
t(lambda: {}[1])
t(lambda: {}[(1, "a")])
t(lambda: {}.pop("a"))
t(lambda: {}.popitem())
t(lambda: {1: 2}.foo)
t(lambda: dict(5))
t(lambda: dict([1]))
t(lambda: dict([(1, 2, 3)]))
t(lambda: {} + {})
t(lambda: {} < {})
t(lambda: {1: 2}.get())
t(lambda: {**5})
t(lambda: {{}: 1})
def change():
    d = {1: 2, 3: 4}
    for k in d:
        d[k + 10] = 1
t(change)
def change():
    d = {1: 2, 3: 4}
    for k in d:
        del d[k]
t(change)
def dele():
    d = {}
    del d["x"]
t(dele)
def attr():
    d = {}
    d.x = 5
t(attr)
