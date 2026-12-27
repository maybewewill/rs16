import math
log = []
def risky(n):
    try:
        try:
            if n == 0: raise KeyError("k")
            if n == 1: raise ValueError("v")
            if n == 2: return "early"
            log.append(f"body{n}")
        except KeyError:
            log.append("key"); raise RuntimeError("from key")
        finally:
            log.append(f"inner{n}")
    except RuntimeError as e:
        log.append(str(e)); return "rt"
    finally:
        log.append(f"outer{n}")
    return "ok"
for n in range(4):
    try:
        print(n, risky(n))
    except Exception as e:
        print(n, repr(e))
print(log)
def gen():
    try:
        yield 1
        yield 2
    except GeneratorExit:
        print("closing"); raise
    finally:
        print("gen finally")
h = gen()
for x in h:
    break
h.close()
g = gen(); next(g); g.close(); print("after")
def in_loop():
    out = []
    for i in range(5):
        try:
            if i % 2: raise ValueError(i)
        except ValueError as e:
            out.append(e.args[0]); continue
        out.append("even")
    return out
print(in_loop())
try:
    math.sqrt(-1)
except ValueError as e:
    print(e)
try:
    x = [1, 2, 3]
    x[10]
except IndexError as e:
    y = str(e)
print(y)
