class M:
    def __init__(self, n, swallow=False): self.n, self.s = n, swallow
    def __enter__(self): print("enter", self.n); return self.n * 2
    def __exit__(self, t, v, tb):
        print("exit", self.n, t.__name__ if t else None, v)
        return self.s
with M("a") as x: print("body", x)
with M("b"), M("c") as y: print(y)
with (M("d") as p, M("e") as q): print(p, q)
with M("s", True): raise ValueError("gone")
print("on")
try:
    with M("r"): raise KeyError("k")
except KeyError as e: print("out", e)
def f():
    with M("ret"): return "value"
print(f())
for i in range(3):
    with M(i):
        if i == 0: continue
        if i == 1: break
def nested():
    with M("o", True):
        with M("i"): raise TypeError("t")
        print("not here")
    print("after"); return 1
nested()
try:
    with 5: pass
except TypeError as e: print(e)
class NoExit:
    def __enter__(self): pass
try:
    with NoExit(): pass
except TypeError as e: print(e)
class NoEnter:
    def __exit__(self, *a): pass
try:
    with NoEnter(): pass
except TypeError as e: print(e)
class BadExit(M):
    def __exit__(self, *a): raise RuntimeError("in exit")
try:
    with BadExit("x"): raise ValueError("first")
except RuntimeError as e: print(e, repr(e.__context__))
def g():
    with M("gen"): yield 1; yield 2
for v in g(): print(v)
class A:
    with M("class") as z: w = z
print(A.w)
with M("t") as (a, b): print(a, b)
