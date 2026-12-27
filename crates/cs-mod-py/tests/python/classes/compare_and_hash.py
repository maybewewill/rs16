class V:
    def __init__(self, *v): self.v = v
    def __eq__(self, o): return isinstance(o, V) and self.v == o.v
    def __lt__(self, o): return self.v < o.v
    def __hash__(self): return hash(self.v)
    def __repr__(self): return "V" + str(self.v)
a, b, c = V(1, 2), V(1, 3), V(1, 2); print(a == c, a != c, a == b, a is c, a < b, a > b, sorted([b, a]), max(a, b), min([b, a]), len({a, b, c}), {a: 1}[c], a in [c], [a, b].index(c), [a, c].count(a), a == "x", a != None, (a, 1) == (c, 1), [a] == [c])
class E:
    def __eq__(self, o): return True
def t(f):
    try: print(f())
    except Exception as e: print(type(e).__name__, "|", e)
t(lambda: hash(E())); t(lambda: {E()}); t(lambda: a <= b); t(lambda: a < 5); t(lambda: object() < object()); print(E() == 5, 5 == E(), E() != 5, object() == object())
