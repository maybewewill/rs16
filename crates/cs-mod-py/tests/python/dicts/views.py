d = {"a": 1, "b": 2}; k, v, i = d.keys(), d.values(), d.items(); print(k, v, i, len(k)); d["c"] = 3; print(k, v, i, "c" in k, 3 in v, ("a", 1) in i, ("a", 2) in i); print(k & {"a", "z"} == {"a"}, k - {"a"} == {"b", "c"}, sorted(k | {"q"}), k == {"a", "b", "c"}, list(i)[0], sum(v), max(d, key=d.get), sorted(d.items(), key=lambda x: -x[1]), k ^ {"a"} == {"b", "c"}, k.isdisjoint({"x"}))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
def grow():
    for x in d: d[x + x] = 1
def shrink():
    for x in d: del d[x]
t(grow); d = {"a": 1, "b": 2}; t(shrink); t(lambda: d.keys()[0]); t(lambda: d["zz"]); t(lambda: d.pop("zz")); t(lambda: {}.popitem()); t(lambda: {[]: 1}); t(lambda: d[[1]]); t(lambda: {{}: 1}); t(lambda: dict(5)); t(lambda: dict([1])); t(lambda: dict([(1, 2, 3)])); t(lambda: d + d); t(lambda: d < d); t(lambda: d.a); t(lambda: d()); t(lambda: d.update(5)); t(lambda: d.get()); t(lambda: {1: 2}[1.5]); t(lambda: del_ if False else dict("ab")); t(lambda: {(1, []): 1})
