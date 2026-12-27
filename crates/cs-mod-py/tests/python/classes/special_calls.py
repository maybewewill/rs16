class Adder:
    def __init__(self, n): self.n = n
    def __call__(self, x, *, times=1): return (self.n + x) * times
print(Adder(2)(3), Adder(2)(3, times=2), list(map(Adder(1), [1, 2])), callable(Adder(1)))
class Trace:
    def __getattribute__(self, n):
        if n.startswith("_"): return object.__getattribute__(self, n)
        return f"<{n}>"
    x = 5
print(Trace().x, Trace().anything, Trace.x)
class Up:
    def __class_getitem__(cls, k): return f"{cls.__name__} of {k}"
print(Up[int] == f"Up of {int}", Up["a"])
class Del:
    def __init__(self): self.a = 1
    def __delattr__(self, n): print("del", n); super().__delattr__(n)
    def __dir__(self): return ["b", "a"]
d = Del(); del d.a; print(hasattr(d, "a"), dir(d))
class Eq:
    def __eq__(self, o): return True
try: hash(Eq())
except TypeError as e: print(e)
print(Eq() == 5, Eq() != 5, 5 == Eq(), Eq() in [1], [1].count(Eq()))
class Str:
    def __str__(self): return "str"
class Rep:
    def __repr__(self): return "rep"
print(Str(), Rep(), str(Rep()), [Rep()], f"{Str()} {Rep()!s} {Rep()!r}", "%s %r" % (Str(), Rep()), "{}".format(Rep()), {"k": Rep()}, (Rep(),))
class Bad:
    def __str__(self): return 5
    def __len__(self): return -1
    def __bool__(self): return "x"
    def __hash__(self): return "h"
    def __iter__(self): return iter([1])
    def __contains__(self, x): return "yes"
for f in (lambda: str(Bad()), lambda: len(Bad()), lambda: bool(Bad()), lambda: hash(Bad()), lambda: 5 in Bad()):
    try: print(f())
    except Exception as e: print(type(e).__name__, e)
