def g():
    while True:
        try: x = yield; print("x", x)
        except ValueError as e: print("caught", e); yield "after"
        except GeneratorExit: print("exit"); return
        finally: print("fin")
a = g(); next(a); a.send(1); print(a.throw(ValueError("v"))); next(a); a.close(); a.close(); print(list(a))
def h(): yield 1
b = h(); next(b)
try: b.throw(KeyError("k"))
except KeyError as e: print("out", e)
c = h()
try: c.throw(KeyError)
except KeyError as e: print("before", repr(e), list(c))
def stubborn():
    try: yield 1
    except GeneratorExit: yield 2
d = stubborn(); next(d)
try: d.close()
except RuntimeError as e: print(e)
def fails(): yield 1; raise ValueError("inside")
e = fails(); print(next(e))
try: next(e)
except ValueError as x: print(x, next(e, "done"))
