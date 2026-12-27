class A:
    def __repr__(self): return "<A>"
class B:
    def __str__(self): return "text"
class C(A):
    def __str__(self): return "C text"
    def __format__(self, s): return f"[{s}]"
print(A(), str(A()), [A()], f"{A()}", f"{A()!r:>5}", "%s %r" % (A(), A()))
print(str(B()), B(), f"{B()}", f"{B():>6}", "%s" % B()) if False else print(B(), f"{B()}")
print(C(), [C()], f"{C()}", f"{C():x}", f"{C()!s}", format(C(), "q"), {C(): 1}, (C(),), {1: C()})
print(" ".join(map(str, [A(), B(), 5])), str([B]) == f"[{B!r}]", B, repr(B))
class Rec:
    def __init__(self): self.me = [self]
    def __repr__(self): return f"Rec({len(self.me)})"
print(Rec(), Rec().me)
try:
    f"{A():>5}"
except TypeError as e:
    print(e)
class Node:
    def __init__(self, v, kids=()): self.v, self.kids = v, list(kids)
    def __repr__(self): return f"{self.v}{self.kids or ''}"
print(Node(1, [Node(2, [Node(3)]), Node(4)]))
class Loop:
    def __repr__(self): return repr(self)
try:
    repr(Loop())
except RecursionError as e:
    print("RecursionError")
l = [1]; l.append(l); print(l, str(l)); d = {}; d["d"] = d; print(d); d["l"] = [d]; print(d)
