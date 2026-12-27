from contextlib import contextmanager, suppress, nullcontext, closing
@contextmanager
def tag(name):
    print(f"<{name}>", end="")
    try: yield name.upper()
    except ValueError as e: print("!", e, end="")
    finally: print(f"</{name}>")
with tag("b") as t: print(t, end="")
with tag("i"): raise ValueError("oops")
try:
    with tag("k"): raise KeyError("k")
except KeyError as e: print("key", e)
with tag("x"), tag("y"): print("in", end="")
with suppress(KeyError, IndexError): {}["a"]
with suppress(ZeroDivisionError): print(1 / 0)
with nullcontext(5) as n: print(n)
class Door:
    def close(self): print("closed")
with closing(Door()) as d: print(type(d).__name__)
@contextmanager
def timed(log): log.append("start"); yield log; log.append("stop")
l = []
with timed(l) as m: m.append("work")
print(l)
@tag("deco")
def f(): print("f", end="")
f(); f()
@contextmanager
def nothing():
    if False: yield
try:
    with nothing(): pass
except RuntimeError as e: print(e)
