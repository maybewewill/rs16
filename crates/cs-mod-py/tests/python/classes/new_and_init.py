class One:
    _it = None
    def __new__(cls):
        if cls._it is None: cls._it = super().__new__(cls); print("new")
        return cls._it
    def __init__(self): print("init")
print(One() is One())
class Even:
    def __new__(cls, v): return object.__new__(cls) if v % 2 == 0 else None
    def __init__(self, v): self.v = v
print(Even(2).v, Even(3))
class NoArgs: pass
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: NoArgs(1)); t(lambda: NoArgs(a=1)); t(lambda: object(1))
class I:
    def __init__(self): return 5
t(lambda: I())
class Sub:
    subs = []
    def __init_subclass__(cls, tag=None, **k): super().__init_subclass__(**k); Sub.subs.append((cls.__name__, tag))
class A(Sub): pass
class B(Sub, tag="b"): pass
print(Sub.subs)
t(lambda: type("Dyn", (A,), {"x": 1, "m": lambda self: self.x})().m())
K = type("K", (), {}); print(K.__name__, K().__class__.__name__, isinstance(K(), K))
t(lambda: type("X", (int, str), {}))
t(lambda: type("X", (bool,), {}))
def cls_kw():
    class X(A, foo=1): pass
t(cls_kw)
class Del:
    def __del__(self): pass
print(type(Del()).__name__)
print(A.__subclasses__(), Sub.__subclasses__()[0].__name__, object.__subclasses__ is not None)
