weights = {"a": 1, "b": 3, "c": 6}
def pick(r):
    total = sum(weights.values()); r *= total
    for k, w in weights.items():
        if r < w: return k
        r -= w
    return k
print([pick(x / 10) for x in range(10)])
