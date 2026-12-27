a = [1, 2, 3, 4]; del a[1], a[-1]; print(a); d = {"x": 1, "y": 2}; del d["x"]; print(d); b = c = 5; del b; print(c); (x, y) = 1, 2; del (x, y)
try: x
except NameError as e: print(e)
class A: z = 1
del A.z; print(hasattr(A, "z")); o = A(); o.q = 1; del o.q
try: del o.q
except AttributeError as e: print(e)
try: del d["nope"]
except KeyError as e: print(repr(e))
try: del a[9]
except IndexError as e: print(e)
def f(): pass
print(f(), f() is None, [None] * 2, None == 0, str(None), [x for x in (None, 0, 1) if x is not None]); ...; print(..., Ellipsis is ..., type(...).__name__, NotImplemented)
