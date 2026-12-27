def f(a: int, b: "str" = "x", *c: float, d: list[int] | None = None, **e: dict[str, int]) -> tuple[int, str]: return a, b
print(f(1)); x: int = 5; y: "undefined_thing"; z: list[int]; print(x)
def g(cb: callable = None) -> None: ...
print(g()); 
class C:
    a: int
    b: str = "b"
    c: list = []
    def m(self: "C") -> "C": return self
print(C().m().b, hasattr(C, "a"), C.b); 
def h[T](x: T) -> T: return x
class Box[T]:
    def __init__(self, v: T): self.v = v
type Pair = tuple[int, int]
print(h(5), Box(3).v)
