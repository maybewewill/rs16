t = (1, 2, 3); print(t[0], t[-1], t[1:], len(t), t + (4,), t * 2, 2 in t, t.index(2), t.count(1), (1,), (), tuple([1, 2]), tuple("ab"), t == (1, 2, 3), t < (1, 3), (1, 2) < (1, 2, 0), max((1, 2), (2, 0)), hash(t) == hash((1, 2, 3)), sorted((3, 1)), a if (a := 5) else 0, *t)
a, b = b, a = (1, 2); print(a, b); x = 1,; print(x, type(x).__name__); (a, (b, c)), d = (1, (2, 3)), 4; print(a, b, c, d)
def t2(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
def setit(): t[0] = 5
def delit(): del t[0]
def few(): a, b = (1,)
def many(): a, b = (1, 2, 3)
def star(): a, b, *c = (1,)
def notit(): a, b = 5
def none(): a, b = None
t2(setit); t2(delit); t2(few); t2(many); t2(star); t2(notit); t2(none); t2(lambda: t[5]); t2(lambda: t + [1]); t2(lambda: t.append(1)); t2(lambda: (1).x); t2(lambda: t["a"]); t2(lambda: () < 1)
