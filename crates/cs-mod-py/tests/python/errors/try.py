def f(x):
    try:
        print("try", x)
        if x == 1: raise ValueError("one")
        if x == 2: return "ret"
        if x == 3: raise KeyError("three")
    except ValueError as e:
        print("except", e)
        return "handled"
    else:
        print("else")
    finally:
        print("finally")
    return "end"
print(f(0), f(1), f(2))
try:
    f(3)
except KeyError as e:
    print("outer", e, repr(e), e.args)
def g():
    try:
        return "try"
    finally:
        return "finally"
def h():
    for i in range(3):
        try:
            if i == 1: continue
            if i == 2: break
            print("body", i)
        finally:
            print("fin", i)
    return i
print(h())
def k():
    try:
        raise ValueError("lost")
    finally:
        print("clean")
try:
    k()
except ValueError as e:
    print(e)
try:
    try:
        1 / 0
    except ZeroDivisionError:
        raise
except ZeroDivisionError as e:
    print("again", e)
try:
    try:
        raise ValueError("a")
    except ValueError as e:
        raise TypeError("b") from e
except TypeError as e:
    print(e, repr(e.__cause__), repr(e.__context__), e.__suppress_context__)
try:
    try:
        raise ValueError("a")
    except ValueError:
        raise TypeError("b")
except TypeError as e:
    print(e, e.__cause__, repr(e.__context__))
try:
    raise ValueError("x") from None
except ValueError as e:
    print(e.__cause__, e.__suppress_context__)
try:
    e
except NameError as x:
    print(x)
for x in [1, 0, "a"]:
    try:
        print(10 / x)
    except (ZeroDivisionError, TypeError) as e:
        print(type(e).__name__)
