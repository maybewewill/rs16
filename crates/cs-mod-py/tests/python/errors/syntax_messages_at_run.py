def check(v):
    if not isinstance(v, int): raise TypeError(f"int wanted, got {type(v).__name__}")
    if v < 0: raise ValueError("negative")
    return v
for v in (1, -1, "a", None):
    try: print(check(v))
    except (TypeError, ValueError) as e: print(f"{type(e).__name__}: {e}")
    finally: print("checked", repr(v))
try: [][0]
except Exception as e: print(isinstance(e, LookupError), e.args, type(e) is IndexError, str(e))
class A: pass
for f in (lambda: A().x, lambda: A.y, lambda: A()(), lambda: A()[0], lambda: len(A()), lambda: A() + 1, lambda: A() < A(), lambda: iter(A()), lambda: 5 in A(), lambda: -A(), lambda: int(A()), lambda: A(1), lambda: None.x, lambda: None[0], lambda: None(), lambda: None + 1, lambda: [1, 2].x, lambda: (5).foo, lambda: print.x, lambda: abs("a"), lambda: isinstance(1, 5), lambda: getattr(5, "zz"), lambda: "a".join(5), lambda: range("a"), lambda: range(1, 2, 0), lambda: zip(1), lambda: enumerate(5), lambda: map(1), lambda: reversed({1}), lambda: next([]), lambda: sum("ab"), lambda: min(), lambda: min(5), lambda: int([]), lambda: hash({}), lambda: divmod("a", 1), lambda: round("x"), lambda: sorted(5), lambda: list(1, 2), lambda: bool(1, 2), lambda: str(1, 2, 3, 4), lambda: type(), lambda: super(), lambda: open):
    try: print("fine" if f() is not None else None)
    except Exception as e: print(type(e).__name__, "|", e)
