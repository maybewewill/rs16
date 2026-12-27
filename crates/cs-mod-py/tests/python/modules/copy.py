import copy
a = [1, [2, 3], {"k": [4]}]; b = copy.copy(a); c = copy.deepcopy(a); a[1].append(9); a[2]["k"].append(5); print(b, c, b[1] is a[1], c[1] is a[1])
class N:
    def __init__(self, v): self.v = v; self.l = [v]
n = N([1]); m = copy.copy(n); d = copy.deepcopy(n); n.v.append(2); print(m.v, d.v, m is n, type(d).__name__, d.l)
l = [1]; l.append(l); k = copy.deepcopy(l); print(k, k[1] is k, k is l); s = {1, 2}; print(copy.copy(s) == s, copy.deepcopy((1, [2])), copy.deepcopy("a"), copy.deepcopy({(1, 2): {3}}))
class C:
    def __copy__(self): return "copied"
    def __deepcopy__(self, memo): return "deep"
print(copy.copy(C()), copy.deepcopy([C()])); shared = [1]; x = copy.deepcopy([shared, shared]); print(x[0] is x[1], copy.deepcopy(len) is len, copy.copy((1, 2)))
class L(list): pass
z = L([1, [2]]); z.name = "n"; y = copy.deepcopy(z); z[1].append(3); print(y, y.name, type(y).__name__)
from collections import defaultdict, OrderedDict, deque, Counter
print(copy.deepcopy(defaultdict(list, {1: [2]})), copy.copy(Counter("aab")), copy.deepcopy(deque([1, [2]])))
