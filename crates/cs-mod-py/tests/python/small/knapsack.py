items = {"awp": (4, 40), "vest": (3, 50), "nade": (1, 100), "ak": (2, 95), "kit": (3, 30)}
def best(cap):
    t = [(0, ())] * (cap + 1)
    for n, (w, v) in items.items():
        for c in range(cap, w - 1, -1): t[c] = max(t[c], (t[c - w][0] + v, t[c - w][1] + (n,)))
    return t[cap]
print(best(5), best(8), best(0))
