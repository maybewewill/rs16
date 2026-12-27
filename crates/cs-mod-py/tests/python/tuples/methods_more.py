t = (1, 2, 3, 2); print(t.count(2), t.index(3), t[1:], t[-1], t + (4,), t * 2, len(t), 2 in t, (1,), (), 1, tuple("ab"), tuple([1]), t < (1, 3), t == (1, 2, 3, 2), hash(t) == hash((1, 2, 3, 2)), sorted(t), max(t), [*t], (lambda: (1, 2))(), t[::-1], ((1, 2), 3)[0][1], (1, 2) + (), isinstance(t, tuple), (1, [2]) == (1, [2])); a = ([],); a[0].append(1); print(a); x = 1,; print(x, type(x).__name__, (5), (5,)[0])
for f in (lambda: t[9], lambda: t.index(9), lambda: t.append(1), lambda: t + [1], lambda: (1, "a") < (1, 2), lambda: hash(([],))):
    try: print(f())
    except Exception as e: print(type(e).__name__, e)
def st(): t[0] = 1
def dl(): del t[0]
for f in (st, dl):
    try: f()
    except TypeError as e: print(e)
try: a[0] += [2]
except TypeError as e: print(e, a)
