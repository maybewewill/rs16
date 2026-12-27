class A(Exception): pass
class B(A): pass
class C(Exception): pass
def f(e):
    try:
        try: raise e
        except B: print("B", end=" "); raise
        except A: print("A", end=" "); raise C("from A")
        else: print("never")
        finally: print("fin", end=" ")
    except (A, C) as x: return type(x).__name__, str(x), type(x.__context__).__name__
for e in (A("1"), B("2"), C("3"), A): print(f(e))
try: raise KeyError("k") from ValueError("v")
except KeyError as e: print(repr(e.__cause__), e.__suppress_context__)
try:
    try: raise A("x")
    except A as e: e.extra = 5; raise
except A as e: print(e.extra, e.args)
try: e
except NameError as x: print(x)
def g():
    try: raise A("lost")
    finally: return "kept"
print(g()); kinds = (ValueError, TypeError)
for v in ("x", None, "5"):
    try: print(int(v))
    except kinds as e: print(type(e).__name__)
try: raise A
except A as e: print(repr(e), e.args, bool(str(e)))
try:
    try: 1 / 0
    except 5: pass
except TypeError as e: print(e)
