def merge(a, b):
    out = dict(a)
    for k, v in b.items(): out[k] = merge(out[k], v) if isinstance(v, dict) and isinstance(out.get(k), dict) else v
    return out
def flat(d, pre=""): return {k2: v2 for k, v in d.items() for k2, v2 in (flat(v, f"{pre}{k}.").items() if isinstance(v, dict) else [(pre + k, v)])}
a = {"hp": 100, "gun": {"ak": 30, "awp": 10}}; print(merge(a, {"gun": {"awp": 5}, "x": None}), a, flat(a), flat({}))
