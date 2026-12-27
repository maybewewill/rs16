def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
n = 0; items = []
def a(): n += 1
def b(): print(n); n = 5
def c():
    if False: x = 1
    return x
def d():
    def inner(): return later
    r = inner(); later = 1; return r
def e(): del n
def f():
    for i in []: pass
    return i
def g(): items.append(1); return items
def h(): items += [1]
def i(): x = 1; del x; return x
def j():
    try: raise ValueError("v")
    except ValueError as err: pass
    return err
def k(): return undefined_name
for one in (a, b, c, d, e, f, g, h, i, j, k): t(one)
print(n, items)
