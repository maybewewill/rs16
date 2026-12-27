class Money:
    def __init__(self, c): self.c = c
    def __add__(self, o): return Money(self.c + (o.c if isinstance(o, Money) else o))
    __radd__ = __add__
    def __sub__(self, o): return Money(self.c - o.c)
    def __mul__(self, n): return Money(self.c * n)
    __rmul__ = __mul__
    def __truediv__(self, n): return Money(self.c / n)
    def __neg__(self): return Money(-self.c)
    def __int__(self): return int(self.c)
    def __float__(self): return float(self.c)
    def __round__(self, n=None): return Money(round(self.c, n))
    def __bool__(self): return self.c != 0
    def __repr__(self): return f"${self.c}"
    def __index__(self): return int(self.c)
m = Money(5); print(m + m, m + 1, 1 + m, sum([m, m]), m - Money(2), m * 2, 2 * m, m / 2, -m, int(m), float(m), round(Money(2.567), 1), bool(Money(0)), [0, 1, 2, 3, 4, 5, 6][m], hex(m), list(range(m))[-1], "ab" * Money(2)); m += 5; print(m); 
class R:
    def __radd__(self, o): return ("radd", o)
    def __rsub__(self, o): return ("rsub", o)
    def __getattr__(self, n): return n
print(1 + R(), "a" + R() if False else "", 1 - R(), [1] + R() if False else "", R().anything)
