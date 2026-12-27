p = [("bo", 3), ("al", 3), ("cy", 1), ("di", 9)]; print(sorted(p, key=lambda x: x[1]), sorted(p, key=lambda x: (-x[1], x[0])), sorted(p, key=lambda x: x[1], reverse=True), sorted(p), sorted([3, 1.5, True]), sorted(["b", "a", "B", "A"]), sorted(["b", "a", "B", "A"], key=str.casefold), sorted({"b": 1, "a": 2}), sorted("hello world".split(), key=len), sorted([[2], [1, 5], [1]]), sorted([None, None], key=lambda x: 0)); l = [3, 1, 2]; print(l.sort(), l, l.sort(key=lambda x: -x), l, sorted(l) is l)
class V:
    n = 0
    def __init__(self, v): self.v = v
    def __lt__(self, o): V.n += 1; return self.v < o.v
    def __repr__(self): return str(self.v)
print(sorted([V(3), V(1), V(2)]), V.n > 0, max([V(1), V(5)], key=lambda v: v.v), min(V(2), V(1)))
try: sorted([V(1), 5])
except TypeError as e: print(e)
def boom(x): raise ValueError(x)
l = [1, 2]
try: l.sort(key=boom)
except ValueError as e: print(e, l)
