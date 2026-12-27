class Money:
    def __init__(self, n): self.n = n
    def __add__(self, o): return Money(self.n + (o.n if isinstance(o, Money) else o)) if isinstance(o, (Money, int)) else NotImplemented
    __radd__ = __add__
    def __sub__(self, o): return Money(self.n - o.n)
    def __mul__(self, k): return Money(self.n * k)
    def __truediv__(self, o): return self.n / o.n if isinstance(o, Money) else Money(self.n / o)
    def __floordiv__(self, k): return Money(self.n // k)
    def __mod__(self, k): return Money(self.n % k)
    def __pow__(self, k): return Money(self.n ** k)
    def __neg__(self): return Money(-self.n)
    def __pos__(self): return self
    def __abs__(self): return Money(abs(self.n))
    def __invert__(self): return "inverted"
    def __int__(self): return int(self.n)
    def __float__(self): return float(self.n)
    def __index__(self): return int(self.n)
    def __round__(self, d=0): return Money(round(self.n, d))
    def __bool__(self): return self.n != 0
    def __lt__(self, o): return self.n < o.n
    def __eq__(self, o): return isinstance(o, Money) and self.n == o.n
    def __hash__(self): return hash(self.n)
    def __iadd__(self, o): self.n += o if isinstance(o, int) else o.n; return self
    def __divmod__(self, k): return divmod(self.n, k)
    def __and__(self, o): return "and"
    def __rshift__(self, o): return f">> {o}"
    def __matmul__(self, o): return "at"
    def __repr__(self): return f"${self.n}"
    def __format__(self, spec): return "$" + format(self.n, spec or ",")
a, b = Money(5), Money(3); print(a + b, a + 1, 1 + a, a - b, a * 2, a / b > 1, a / 2, a // 2, a % 3, a ** 2, -a, +a, abs(Money(-1)), ~a, int(a), float(a), [0, 1, 2, 3, 4, 5][a], round(Money(2.567), 1), bool(Money(0)), a < b, a > b, sorted([a, b]), max(a, b), a == Money(5), a != b, {a: 1}[Money(5)], divmod(a, 2), a & b, a >> 1, a @ b, f"{Money(12345)} {a:>4} {a!r}", sum([a, b]), range(a)[-1], "x" * b, hex(a))
c = a; c += 10; print(a is c, a); a -= b; print(a, c)
for f in (lambda: a + "x", lambda: "x" + a, lambda: a <= b, lambda: a | b, lambda: 2 * a, lambda: a[0]):
    try: print(f())
    except TypeError as e: print(e)
