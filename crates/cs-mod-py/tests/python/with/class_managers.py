class M:
    def __init__(self, name, eat=()): self.name, self.eat = name, eat
    def __enter__(self): print("in", self.name); return self
    def __exit__(self, kind, value, tb): print("out", self.name, kind.__name__ if kind else None, value); return kind is not None and issubclass(kind, self.eat)
with M("a") as a, M("b"): print(a.name)
with M("e", ValueError): raise ValueError("eaten"); print("never")
try:
    with M("o"), M("i"): 1 / 0
except ZeroDivisionError as e: print("got", e)
def f():
    with M("r"): return "value"
print(f())
for i in range(3):
    with M(i):
        if i == 0: continue
        break
with M("x", KeyError):
    with M("y"): {}["k"]
print("end")
class BadEnter:
    def __enter__(self): raise ValueError("enter")
    def __exit__(self, *a): print("not called")
try:
    with BadEnter(): print("no")
except ValueError as e: print(e)
class BadExit:
    def __enter__(self): return 1
    def __exit__(self, *a): raise RuntimeError("exit")
try:
    with BadExit(): raise ValueError("body")
except RuntimeError as e: print(e, repr(e.__context__))
