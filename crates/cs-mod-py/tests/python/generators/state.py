def gen():
    print("start"); x = yield 1; print("got", x); y = yield x * 2 if x else 0; print("got", y); return "end"
g = gen(); print(next(g)); print(g.send(5)); 
try: g.send("last")
except StopIteration as e: print("stop", e.value)
def average():
    total = n = 0; avg = None
    while True: total += yield avg; n += 1; avg = total / n
a = average(); next(a); print(a.send(10), a.send(20), a.send(30)); a.close()
try: a.send(1)
except StopIteration: print("closed")
def t(f):
    try: print(f())
    except Exception as e: print(type(e).__name__, "|", e)
t(lambda: gen().send(1)); t(lambda: next(none) if False else next(iter([]))); t(lambda: len(gen())); t(lambda: gen()[0]); 
def again():
    yield next(me)
me = again(); t(lambda: next(me))
