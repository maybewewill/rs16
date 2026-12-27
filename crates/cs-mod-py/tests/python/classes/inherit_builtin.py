class L(list):
    def total(self): return sum(self)
    def append(self, x): super().append(x * 2)
l = L([1, 2]); l.append(3); print(l, l.total(), len(l), l[0], l[1:], isinstance(l, list), l == [1, 2, 6], type(l).__name__, type(l[1:]).__name__, l + [1])
class D(dict):
    def __missing__(self, k): return f"no {k}"
    def __setitem__(self, k, v): super().__setitem__(k.lower(), v)
d = D(); d["A"] = 1; print(d["a"], d["zz"], d, len(d), "a" in d, d.get("q"), list(d.items()), {**d})
class S(str):
    def shout(self): return self.upper() + "!"
s = S("abc"); print(s.shout(), s + "d", s == "abc", {s: 1}["abc"], len(s), f"{s:>5}", type(s.upper()).__name__, repr(s), s[0])
class I(int):
    def __repr__(self): return f"I{int(self)}"
    @property
    def double(self): return self * 2
i = I(5); print(i, i.double, i + 1, [i], {5: "x"}[i], i == 5, hash(i) == hash(5), isinstance(i, int), f"{i:03}", str(i), "%d" % i, range(i))
class T(tuple):
    def __new__(cls, a, b): return super().__new__(cls, (a, b))
    @property
    def first(self): return self[0]
t = T(1, 2); print(t, t.first, t == (1, 2), len(t), hash(t) == hash((1, 2)), a := t[1])
class F(float): pass
print(F(1.5) + 1, F(2.0), type(F(1)).__name__)
class St(set):
    def add(self, x): super().add(str(x))
z = St(); z.add(1); print(z, "1" in z, len(z))
class E(Exception):
    def __init__(self, code): super().__init__(f"code {code}"); self.code = code
try:
    raise E(5)
except E as e:
    print(e, e.code, e.args, repr(e))
