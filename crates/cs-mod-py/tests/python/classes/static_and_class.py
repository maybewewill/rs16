class Date:
    fmt = "-"
    made = []
    def __init__(self, y, m): self.y, self.m = y, m; self.made.append(self)
    @classmethod
    def parse(cls, s): return cls(*map(int, s.split(cls.fmt)))
    @staticmethod
    def ok(s): return s.count("-") == 1
    @classmethod
    def total(cls): return len(cls.made)
    def __repr__(self): return f"{type(self).__name__}({self.y}, {self.m})"
class Us(Date): fmt = "/"
print(Date.parse("2024-5"), Us.parse("2024/6"), Date.ok("1-2"), Us(1, 2).ok("x"), Date.total(), Us.total(), Date(1, 2).parse("3-4"), Us.made is Date.made)
class Single:
    _one = None
    def __new__(cls, *a):
        if cls._one is None: cls._one = super().__new__(cls)
        return cls._one
    def __init__(self, v): self.v = v
a, b = Single(1), Single(2); print(a is b, a.v, b.v)
class Tools:
    @staticmethod
    def add(a, b): return a + b
    twice = staticmethod(lambda x: x * 2)
    def use(self): return self.add(1, 2) + self.twice(3) + Tools.add(1, 1)
print(Tools().use())
