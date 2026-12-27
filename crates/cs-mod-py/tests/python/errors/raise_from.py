def t(f):
    try: f()
    except Exception as e: print(type(e).__name__, e, "| cause", repr(e.__cause__), "| context", repr(e.__context__), e.__suppress_context__)
def a():
    try: int("x")
    except ValueError as e: raise RuntimeError("bad") from e
def b():
    try: int("x")
    except ValueError: raise RuntimeError("bad")
def c():
    try: int("x")
    except ValueError: raise RuntimeError("bad") from None
def d():
    try: 1 / 0
    except ZeroDivisionError: raise
def e(): raise ValueError("a", 1) from KeyError("k")
def f(): raise
def g(): raise 5
def h(): raise ValueError from 5
def i(): raise ValueError
for x in (a, b, c, d, e, f, g, h, i): t(x)
