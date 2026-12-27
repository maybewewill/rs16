class C:
    def __init__(self, v): self.v = v
    def __lt__(self, o): print("lt", self.v, o.v); return self.v < o.v
    def __le__(self, o): return self.v <= o.v
    def __gt__(self, o): print("gt", self.v, o.v); return self.v > o.v
    def __eq__(self, o): print("eq", self.v, getattr(o, "v", o)); return self.v == getattr(o, "v", o)
    def __repr__(self): return f"C{self.v}"
a, b, c = C(1), C(2), C(1)
print(a < b, a > b, a <= b, a >= b, a == c, a != c)
print(a in [b, c], [a] == [c], [a, b].index(c), [a, c].count(a), (a,) == (c,), {1: a} == {1: c})
print(sorted([b, a]), max(a, b), min([b, a]))
print(a == 1, 1 == a, a is c)
try:
    hash(a)
except TypeError as e:
    print(e)
try:
    {a: 1}
except TypeError as e:
    print(e)
class D:
    def __eq__(self, o): return NotImplemented
print(D() == D(), D() == 5, D() != 5)
class E:
    def __eq__(self, o): return "yes"
    def __ne__(self, o): return "no"
print(E() == 1, E() != 1, 1 == E(), [E()] == [1])
class F(C):
    pass
print(C(1) == F(1))
