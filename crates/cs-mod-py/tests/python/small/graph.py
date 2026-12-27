g = {"a": ["b", "c"], "b": ["d"], "c": ["d"], "d": ["e"], "e": []}
def paths(a, b, p=()): p += (a,); return [p] if a == b else [q for n in g[a] for q in paths(n, b, p)]
def order(g):
    seen, out = set(), []
    def go(n):
        if n in seen: return
        seen.add(n); [go(m) for m in g[n]]; out.append(n)
    for n in g: go(n)
    return out[::-1]
print(paths("a", "e"), order(g), {n: sum(n in v for v in g.values()) for n in g})
