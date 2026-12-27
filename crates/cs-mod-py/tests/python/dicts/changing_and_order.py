d = {"z": 1, "a": 2}; d["m"] = 3; d["z"] = 9; print(list(d), d); d["z"] = d.pop("z"); print(list(d)); k = d.keys(); v = d.values(); i = d.items(); d["new"] = 0; print(k, v, i, len(k), "new" in k, 0 in v, ("new", 0) in i); print({**{"a": 1}, "b": 2, **{"a": 3}}, dict({"a": 1}, b=2), {i: i * i for i in range(3)}, {k: [] for k in "ab"}); a, b = {"x": {"y": 1}}, None; b = a.copy(); b["x"]["y"] = 2; print(a, a == b, a is b); n = {}; n.setdefault("l", []).append(1); n.setdefault("l", []).append(2); print(n); g = {}
for w in "the cat the dog".split(): g[w] = g.get(w, 0) + 1
print(g, sorted(g.items(), key=lambda x: (-x[1], x[0])), {v: k for k, v in g.items()}, min(g, key=g.get)); 
for k, v in sorted(g.items()): print(k, v, end="; ")
print({1: "i", "1": "s", 1.5: "f", None: "n", (1,): "t", True: "b"}, {0: "a"}[False], {1.0: "x"}[1], {"a": 1} == {"a": 1.0}, len({1, 1.0, True}))
