class V:
    def __init__(self, x, y): self.x, self.y = x, y
    def __repr__(self): return f"V({self.x}, {self.y})"
    def __add__(self, o): return V(self.x + o.x, self.y + o.y) if isinstance(o, V) else NotImplemented
    def __sub__(self, o): return V(self.x - o.x, self.y - o.y)
    def __mul__(self, k): return V(self.x * k, self.y * k)
    def __rmul__(self, k): return self * k
    def __truediv__(self, k): return V(self.x / k, self.y / k)
    def __floordiv__(self, k): return V(self.x // k, self.y // k)
    def __mod__(self, k): return V(self.x % k, self.y % k)
    def __pow__(self, k): return V(self.x ** k, self.y ** k)
    def __matmul__(self, o): return self.x * o.x + self.y * o.y
    def __neg__(self): return V(-self.x, -self.y)
    def __pos__(self): return self
    def __invert__(self): return V(self.y, self.x)
    def __abs__(self): return (self.x ** 2 + self.y ** 2) ** 0.5
    def __eq__(self, o): return isinstance(o, V) and (self.x, self.y) == (o.x, o.y)
    def __hash__(self): return hash((self.x, self.y))
    def __bool__(self): return bool(self.x or self.y)
    def __iter__(self): yield self.x; yield self.y
    def __round__(self, n=0): return V(round(self.x, n), round(self.y, n))
    def __and__(self, o): return "and"
    def __or__(self, o): return "or"
    def __xor__(self, o): return "xor"
    def __lshift__(self, o): return "<<"
    def __rshift__(self, o): return ">>"
    def __divmod__(self, o): return "divmod"
    def __int__(self): return 7
    def __float__(self): return 7.5
    def __index__(self): return 2
a, b = V(1, 2), V(3, 4)
print(a + b, a - b, a * 2, 2 * a, b / 2, b // 2, b % 2, a ** 2, a @ b, -a, +a, ~a, abs(b))
print(a == V(1, 2), a != b, a == 5, a != 5, {a: 1}[V(1, 2)], V(1, 2) in {a}, bool(V(0, 0)), not a)
x, y = b; print(x, y, list(a), tuple(a), sum(b), round(V(1.234, 5.678), 1), a & b, a | b, a ^ b, a << b, a >> b, divmod(a, b))
print(int(a), float(a), [10, 20, 30][a], "abc"[a], hex(a), range(a), [1, 2, 3, 4][:a])
c = a; c += b; print(c, a is c)
try:
    a + 5
except TypeError as e:
    print(e)
try:
    5 + a
except TypeError as e:
    print(e)
try:
    a < b
except TypeError as e:
    print(e)
class I:
    def __init__(self): self.log = []
    def __iadd__(self, o): self.log.append(o); return self
    def __radd__(self, o): return ("radd", o)
    def __rsub__(self, o): return ("rsub", o)
i = I(); j = i; i += 1; i += 2; print(i.log, i is j, 5 + i, 5 - i)
print(sum([I()], 5)[0])
