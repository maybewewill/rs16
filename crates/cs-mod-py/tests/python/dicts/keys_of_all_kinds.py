d = {1: "i", "1": "s", (1, 2): "t", None: "n", 2.5: "f", frozenset([1]): "fs", b"x": "b", False: "no"}; print(d[1], d["1"], d[1, 2], d[None], d[2.5], d[frozenset([1])], d[b"x"], d[0], d[True], len(d)); print(d); 
class K:
    def __init__(self, n): self.n = n
    def __hash__(self): return hash(self.n)
    def __eq__(self, o): return self.n == (o.n if isinstance(o, K) else o)
    def __repr__(self): return f"K{self.n}"
e = {K(1): "a"}; print(e[K(1)], K(2) in e, e[1], 1 in e, e.get("x")); e[K(1)] = "b"; print(e, len({K(1), K(1), 1, K(2)})); f = {1: "one"}; print(f[K(1)], K(1) in {1, 2}, [K(1)] == [1], K(3) in [1, 2, 3])
o = object(); p = {o: 1, len: 2, int: 3, K: 4}; print(p[o], p[len], p[int], p[K], object() in p)
