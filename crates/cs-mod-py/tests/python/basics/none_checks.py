def find(l, x):
    for i, v in enumerate(l):
        if v == x: return i
r = find([1, 2], 5); print(r, r is None, r is not None, find([1, 2], 1) is None, find([1, 2], 1) or "zero is false")
def nothing(): pass
def bare(): return
print(nothing(), bare(), print("x"))
