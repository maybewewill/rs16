class P:
    """A point."""
    count = 0
    def __init__(self, x, y=0):
        self.x, self.y = x, y
        P.count += 1
    def move(self, dx, dy=0):
        self.x += dx; self.y += dy
        return self
    def __repr__(self):
        return f"P({self.x}, {self.y})"
p = P(1, 2)
print(p, p.move(1).move(1, 1), p.x, P.count, p.count, P.__doc__, P.__name__, type(p).__name__)
p.count = 9; print(p.count, P.count, p.__dict__, "x" in p.__dict__)
print([P(1), P(2, 3)], {"p": P(5)}, str(P(1)), f"{P(1)!s:>10}|{P(1)}")
m = p.move; m(5); print(p, P.move(p, 1), m.__name__, m.__self__ is p, m.__func__ is P.move)
class Q(P):
    def __init__(self, x):
        super().__init__(x, x)
        self.z = 1
    def move(self, dx, dy=0):
        r = super().move(dx * 2, dy)
        return r
q = Q(3); print(q, q.move(1), isinstance(q, P), isinstance(p, Q), issubclass(Q, P), Q.__bases__ == (P,), [c.__name__ for c in Q.__mro__])
print(hasattr(q, "z"), getattr(q, "nope", "none"), q.__class__ is Q, type(q) is Q, Q.__qualname__, Q.__module__)
class Empty: pass
e = Empty(); e.a = 1; e.b = [1]; print(vars(e), e == e, e == Empty(), e != Empty(), bool(e))
del e.a; print(vars(e))
class S:
    items = []
    def add(self, x): self.items.append(x)
a, b = S(), S(); a.add(1); print(b.items, S.items is a.items)
