order = []
def risky(n):
    try:
        order.append(n)
        if n == 0: raise ValueError("deep")
        risky(n - 1)
    except KeyError: order.append("never")
    finally: order.append(-n)
try: risky(3)
except ValueError as e: print(e, order)
def first_ok(*fs):
    for f in fs:
        try: return f()
        except (ValueError, TypeError) as e: last = e
        except Exception: raise
    raise last if False else RuntimeError("none")
print(first_ok(lambda: int("x"), lambda: None + 1, lambda: 5))
try: first_ok(lambda: int("x"))
except RuntimeError as e: print(e)
errs = []
for v in ["1", "x", None, "3"]:
    try: errs.append(int(v))
    except (TypeError, ValueError) as e: errs.append(type(e).__name__)
print(errs); 
def retry(f, n):
    for i in range(n):
        try: return f(i)
        except ValueError:
            if i == n - 1: raise
            print("again", i, end=" ")
print(retry(lambda i: i if i == 2 else int("x"), 5))
try: retry(lambda i: int("bad"), 2)
except ValueError as e: print(e)
