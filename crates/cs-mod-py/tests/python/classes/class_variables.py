class A:
    items = []; n = 0
    def __init__(self): self.own = []; A.n += 1; self.items.append(self.n)
a, b = A(), A(); print(a.items, b.items is A.items, A.n, a.n, a.own is b.own); a.items = "mine"; print(a.items, b.items, "items" in vars(a), "items" in vars(b)); A.new = 5; print(b.new); del A.new; print(hasattr(b, "new")); 
class B(A): n = 100
print(B().n, A.n, B.n, B.items is A.items); 
class C:
    x = 5; y = x + 1; z = [i * 2 for i in range(3)]
    def f(): return "in body"
    v = f()
    for q in range(3): pass
    if x > 3: big = True
    del x
print(C.y, C.z, C.v, C.q, C.big, hasattr(C, "x"), sorted(k for k in vars(C) if not k.startswith("_")))
def make(n):
    class Made:
        size = n
        def get(self): return n + self.size
    Made.__name__ = f"Made{n}"; return Made
print(make(3)().get(), make(4).__name__, make(1) is make(1))
