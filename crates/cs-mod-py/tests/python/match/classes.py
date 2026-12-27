from dataclasses import dataclass
@dataclass
class Point: x: int; y: int
class Old:
    __match_args__ = ("name", "n")
    def __init__(self, name, n): self.name, self.n = name, n
def f(s):
    match s:
        case Point(0, 0): return "origin"
        case Point(x=0, y=y) | Point(x=y, y=0): return f"axis {y}"
        case Point(x, y) if x == y: return f"diagonal {x}"
        case Point(x=int(x)): return f"point {x}"
        case Old("boss", n=n): return f"boss {n}"
        case Old(name): return name
        case [Point(), Point() as p]: return f"two, last {p}"
        case {"at": Point(x, _), **rest}: return f"at {x} {rest}"
        case (str() as a, (b, c)): return a, b, c
    return "nothing"
for v in (Point(0, 0), Point(0, 5), Point(5, 0), Point(2, 2), Point(1, 2), Old("boss", 3), Old("al", 1), [Point(1, 1), Point(2, 1)], {"at": Point(9, 1), "z": 0}, ("a", [1, 2]), 5): print(f(v))
try:
    match Point(1, 2):
        case Point(a, b, c): pass
except TypeError as e: print(e)
