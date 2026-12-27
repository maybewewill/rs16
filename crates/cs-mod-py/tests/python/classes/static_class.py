class A:
    made = 0
    def __init__(self, v=0): self.v = v
    @staticmethod
    def add(a, b): return a + b
    @classmethod
    def make(cls, v): cls.made += 1; return cls(v)
    @classmethod
    def name(cls): return cls.__name__
class B(A):
    @classmethod
    def make(cls, v): return super().make(v * 2)
print(A.add(1, 2), A().add(3, 4), A.make(5).v, B.make(5).v, type(B.make(1)).__name__, A.name(), B.name(), B().name(), A.made, B.made)
print(A.make.__func__.__name__, A.add is A.add, A.name.__self__ is A)
class C:
    @staticmethod
    def helper(x): return x * 2
    table = {"d": helper}
    value = helper(4)
print(C.value, C.table["d"](5))
class D:
    @classmethod
    @property
    def x(cls): return 1
class Meta(type):
    def __call__(cls, *a): print("making", cls.__name__); return super().__call__(*a)
    def __getitem__(cls, k): return k
    @property
    def kind(cls): return "kind of " + cls.__name__
class M(metaclass=Meta):
    def __init__(self, x): self.x = x
print(M(3).x, M["a"], M.kind, type(M).__name__)
