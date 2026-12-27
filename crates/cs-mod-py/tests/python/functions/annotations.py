def f(a: int, b: "str" = "x", *c: float, d: list[int] = None, **e: dict) -> bool:
    x: int = 5
    y: str
    return x
print(f(1), f.__name__)
n: int = 3
class A:
    x: int = 1
    y: str
print(n, A.x, hasattr(A, "y"))
def g(x: "Undefined" = 1) -> "Nothing": return x
print(g())
def h():
    z: undefined_name = 3
    return z
print(h())
print(int | None, list[int], dict[str, int], isinstance(5, int | str), isinstance("a", (int, str)))
