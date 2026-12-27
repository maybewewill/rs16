class A:
    def __init__(self): self.x = 1
    def __getattr__(self, name):
        if name.startswith("_"): raise AttributeError(name)
        return "made " + name
a = A(); print(a.x, a.foo, getattr(a, "bar"), hasattr(a, "_no"), getattr(a, "_no", 3))
class B:
    def __setattr__(self, name, v): print("set", name, v); object.__setattr__(self, name, v * 2)
    def __delattr__(self, name): print("del", name); super().__delattr__(name)
b = B(); b.x = 5; print(b.x); del b.x; print(vars(b))
class C:
    def __getattribute__(self, name):
        if name == "secret": return "hidden"
        return super().__getattribute__(name)
c = C(); c.y = 1; print(c.secret, c.y)
class D(dict):
    __getattr__ = dict.get
    __setattr__ = dict.__setitem__
d = D(a=1); d.b = 2; print(d.a, d.b, d.c, d)
class Slot:
    __slots__ = ("a", "b")
    def __init__(self): self.a = 1
s = Slot(); print(s.a)
try:
    s.b
except AttributeError as e:
    print(e)
try:
    s.c = 1
except AttributeError as e:
    print(e)
class Desc:
    def __set_name__(self, owner, name): self.name = "_" + name; print(owner.__name__, name)
    def __get__(self, obj, cls=None):
        if obj is None: return self
        return getattr(obj, self.name, "unset")
    def __set__(self, obj, v):
        if v < 0: raise ValueError(f"{self.name} < 0")
        setattr(obj, self.name, v)
class Acc:
    money = Desc()
    level = Desc()
x = Acc(); print(x.money); x.money = 5; print(x.money, vars(x), type(Acc.money).__name__)
try:
    x.level = -1
except ValueError as e:
    print(e)
