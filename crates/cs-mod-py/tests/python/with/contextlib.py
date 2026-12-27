from contextlib import contextmanager, suppress, closing, nullcontext
@contextmanager
def tag(name):
    print(f"<{name}>")
    try:
        yield name.upper()
    except ValueError as e:
        print("saw", e)
    finally:
        print(f"</{name}>")
with tag("b") as t: print(t)
with tag("v"): raise ValueError("bad")
try:
    with tag("k"): raise KeyError("key")
except KeyError as e: print("key out", e)
with suppress(KeyError, ZeroDivisionError): 1 / 0
print("next")
class C:
    def close(self): print("closed")
with closing(C()) as c: print(type(c).__name__)
with nullcontext(5) as n: print(n)
@contextmanager
def never():
    if False: yield
try:
    with never(): pass
except RuntimeError as e: print(e)
@contextmanager
def twice():
    yield 1
    yield 2
try:
    with twice(): pass
except RuntimeError as e: print(e)
@tag("deco")
def work(): print("working"); return 3
print(work(), work.__name__)
@contextmanager
def change(d, k, v):
    old = d.get(k); d[k] = v
    try: yield d
    finally: d[k] = old
s = {"a": 1}
with change(s, "a", 2): print(s)
print(s)
