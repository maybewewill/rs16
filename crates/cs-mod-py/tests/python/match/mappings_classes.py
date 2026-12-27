def f(x):
    match x:
        case {"type": "point", "x": x, "y": y}: return f"point {x} {y}"
        case {"type": "circle", **rest}: return f"circle {rest}"
        case {1: v}: return f"one {v}"
        case {"k": [a, *_]}: return f"list {a}"
        case {}: return "a dict"
print(f({"type": "point", "x": 1, "y": 2, "z": 3}), f({"type": "circle", "r": 5}), f({1: "a"}), f({"k": [7, 8]}), f({}), f({"q": 1}), f([]))
class P:
    __match_args__ = ("x", "y")
    def __init__(self, x, y): self.x, self.y = x, y
class Q:
    def __init__(self, v): self.v = v
def g(p):
    match p:
        case P(0, 0): return "origin"
        case P(x, 0): return f"on x {x}"
        case P(x=0, y=y): return f"on y {y}"
        case P(x, y) if x == y: return f"diagonal {x}"
        case P(): return "somewhere"
        case Q(v=[a, b]): return f"Q {a} {b}"
        case Q(v=P(x, y)): return f"Q of {x} {y}"
        case Q(): return "Q"
        case int() | float(): return "number"
        case list() | tuple(): return "row"
        case dict(d): return f"dict {len(d)}"
print(g(P(0, 0)), g(P(3, 0)), g(P(0, 4)), g(P(2, 2)), g(P(1, 2)), g(Q([1, 2])), g(Q(P(1, 2))), g(Q(5)), g(5), g([1]), g({1: 2}), g("s"))
try:
    match Q(1):
        case Q(1): print("no")
except TypeError as e: print(e)
try:
    match P(1, 2):
        case P(1, 2, 3): print("no")
except TypeError as e: print(e)
match (1, 2):
    case (a, b): pass
print(a, b)
match 5:
    case n if n > 10: print("big")
    case n: print("small", n)
match = 3; case = 4; print(match, case)
match {"a": {"b": [1, 2, {"c": 3}]}}:
    case {"a": {"b": [_, _, {"c": deep}]}}: print(deep)
