from collections import defaultdict, Counter, OrderedDict, ChainMap
d = defaultdict(list); d["a"].append(1); d["a"].append(2); d["b"]; print(d, dict(d), len(d), "c" in d, d.get("c"), d["a"])
n = defaultdict(int); 
for c in "hello": n[c] += 1
print(n, sorted(n.items()), n.default_factory, defaultdict(lambda: 5)["x"], defaultdict(None, {1: 2}))
t = defaultdict(lambda: defaultdict(int)); t["x"]["y"] += 3; print(t["x"]["y"], t["q"]["z"])
try:
    defaultdict(5)
except TypeError as e: print(e)
try:
    defaultdict()["a"]
except KeyError as e: print(repr(e))
c = Counter("abracadabra"); print(c, c["a"], c["zz"], c.most_common(2), sum(c.values()), c.total(), list(Counter(a=2, b=1).elements()))
c.update("aaa"); c.subtract({"a": 1, "q": 2}); print(c, c + Counter(), -c, c["q"])
x, y = Counter(a=3, b=1), Counter(a=1, b=2); print(x + y, x - y, x & y, x | y, x == Counter(b=1, a=3), x == {"a": 3, "b": 1})
print(Counter([1, 1, 2]), Counter({"x": 5}), Counter(), dict(Counter("aab")), Counter("ab") <= Counter("aabb"), max(c, key=c.get))
del c["nope"]; print(isinstance(c, dict), Counter(["b", "a", "a", "b", "c"]).most_common())
o = OrderedDict([("a", 1), ("b", 2), ("c", 3)]); o.move_to_end("a"); print(o, list(o)); o.move_to_end("c", last=False); print(o)
print(o.popitem(), o.popitem(last=False), o, OrderedDict(a=1, b=2) == OrderedDict(b=2, a=1), OrderedDict(a=1) == {"a": 1}, OrderedDict())
m = ChainMap({"a": 1}, {"a": 2, "b": 3}); print(m["a"], m["b"], len(m), sorted(m), "b" in m, m.get("z", 0), m); m["b"] = 9; print(m.maps, m.new_child({"c": 1})["c"], m.parents)
