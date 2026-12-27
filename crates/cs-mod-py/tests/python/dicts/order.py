d = {}
for w in "the quick the lazy the dog".split():
    d[w] = d.get(w, 0) + 1
print(d)
del d["the"]; d["the"] = 9; print(d)
d["quick"] = 5; print(d)
print({v: k for k, v in d.items()})
groups = {}
for n in range(6):
    groups.setdefault("even" if n % 2 == 0 else "odd", []).append(n)
print(groups)
nested = {"a": {"b": [1, {"c": 2}]}}
nested["a"]["b"][1]["c"] += 5; print(nested)
d = {"a": 1}; d["self"] = d; print(d)
l = [1]; l.append(l); print(l)
big = {i: i * i for i in range(300)}
print(len(big), big[299], sum(big), sum(big.values()))
print(next(iter({"first": 1})), min({3: 1, 2: 5}), sorted({"b": 1, "a": 2}.items()))
