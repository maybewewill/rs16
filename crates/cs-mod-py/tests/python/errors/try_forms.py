def f(x):
    try:
        print("try", end=" ")
        if x == 1: raise ValueError("one")
        if x == 2: return "ret"
        if x == 3: 1 / 0
        if x == 4: {}["k"]
    except ValueError as e: print("value", e, end=" ")
    except (ZeroDivisionError, KeyError) as e: print(type(e).__name__, e, end=" ")
    else: print("else", end=" ")
    finally: print("finally", end=" ")
    return "end"
for i in range(5): print(f(i))
def g():
    try: return "try"
    finally: return "finally wins"
def h():
    for i in range(3):
        try: continue
        finally: print("f", i, end=" ")
    while True:
        try: break
        finally: print("b", end=" ")
    try: x = 1; return x
    finally: x = 5
print(g(), h())
try:
    try: raise KeyError("a")
    finally: print("inner")
except LookupError as e: print("outer", repr(e))
try: pass
except: print("no")
else: print("fine")
try: raise RuntimeError
except: print("bare")
