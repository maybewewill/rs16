class Base:
    def __init__(self, **k): print("Base", k)
    def hi(self): return ["Base"]
class L(Base):
    def __init__(self, l=1, **k): print("L", l); super().__init__(**k)
    def hi(self): return ["L"] + super().hi()
class R(Base):
    def __init__(self, r=2, **k): print("R", r); super().__init__(**k)
    def hi(self): return ["R"] + super().hi()
class D(L, R):
    def hi(self): return ["D"] + super().hi()
d = D(l=5, r=6); print(d.hi(), [c.__name__ for c in D.__mro__], super(L, d).hi())
class X(D):
    def hi(self): return super(D, self).hi()
    def attr(self): return super().hi.__name__
print(X().hi(), X().attr())
try:
    class Bad(Base, L): pass
except TypeError as e:
    print(e)
def f(): super()
try:
    f()
except RuntimeError as e:
    print(e)
class G:
    def m(self):
        def inner(): return super(G, self).__repr__()[:3]
        return inner()
    def n(self): return [super(G, self).__str__()[:3] for _ in range(1)]
print(G().m(), G().n())
class K(int):
    def __add__(self, o): return K(super().__add__(o) + 100)
print(K(1) + 2, type(K(1) + 2).__name__, K(5) * 2, K(3) == 3)
try:
    super(G, 5)
except TypeError as e:
    print(e)
try:
    d2 = D.nothing
except AttributeError as e:
    print(e)
try:
    class S(Base):
        def m(self): return super().nothing
    S().m()
except AttributeError as e:
    print(e)
