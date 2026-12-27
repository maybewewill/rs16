class A: pass
a = A(); print(type(a) is A, type(A) is type, type(5), type("a"), type(None), type([]), type(print).__name__, type(lambda: 0).__name__, type(a).__name__, A.__name__, type(type(a)).__name__, type(5) == int, type("") in (str, int), type(A.__init__).__name__ if False else "")
D = type("D", (A,), {"x": 5, "hi": lambda self: "hi" + str(self.x)}); print(D().hi(), D.__name__, issubclass(D, A), D.__mro__[1] is A); a.__class__ = D; print(a.hi(), isinstance(a, D))
class Meta(type):
    seen = []
    def __new__(m, name, bases, ns, **kw): c = super().__new__(m, name, bases, ns); m.seen.append(name); c.kw = kw; return c
    def __call__(cls, *a): print("making", cls.__name__); return super().__call__(*a)
    def __getitem__(cls, i): return f"{cls.__name__}[{i}]"
    def __len__(cls): return 7
    @property
    def tag(cls): return cls.__name__.lower()
class X(metaclass=Meta, flag=1): pass
class Y(X): pass
print(Meta.seen, X.kw, X[3], len(Y), Y.tag, type(Y) is Meta, isinstance(X, Meta)); X()
class Plug:
    all = {}
    def __init_subclass__(cls, name=None, **kw): super().__init_subclass__(**kw); Plug.all[name or cls.__name__] = cls
class One(Plug): pass
class Two(Plug, name="second"): pass
print(sorted(Plug.all), Plug.all["second"] is Two)
