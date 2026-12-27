def avg():
    total = n = 0
    value = None
    while True:
        x = yield value
        if x is None: return total
        total += x; n += 1
        value = total / n
a = avg(); print(next(a), a.send(10), a.send(20))
try:
    a.send(None)
except StopIteration as e:
    print("ret", e.value)
def guard():
    while True:
        try:
            x = yield "ready"
            print("got", x)
        except ValueError as e:
            print("caught", e)
            yield "after"
g = guard(); print(next(g), g.send(1), g.throw(ValueError("v")), next(g))
try:
    g.throw(KeyError("k"))
except KeyError as e:
    print("out", e)
try:
    next(g)
except StopIteration:
    print("finished")
def outer():
    r = yield from inner()
    print("inner gave", r)
    yield from [7, 8]
    return "o"
def inner():
    x = yield 1
    print("inner got", x)
    try:
        yield 2
    except ValueError:
        yield "handled"
    return "i"
o = outer(); print(next(o), o.send("hey"), o.throw(ValueError()), next(o), next(o))
try:
    next(o)
except StopIteration as e:
    print(e.value)
g = avg()
try:
    g.send(5)
except TypeError as e:
    print(e)
def self_run():
    yield next(me)
me = self_run()
try:
    next(me)
except ValueError as e:
    print(e)
def bad():
    yield 1
    raise StopIteration("x")
b = bad(); next(b)
try:
    next(b)
except RuntimeError as e:
    print(e, repr(e.__cause__))
def closing():
    try: yield 1
    except GeneratorExit: yield 2
c = closing(); next(c)
try:
    c.close()
except RuntimeError as e:
    print(e)
c = avg(); c.close(); print(next(c, "closed"))
def ex():
    x = 1 / (yield)
    yield x
e = ex(); next(e); print(e.send(4))
