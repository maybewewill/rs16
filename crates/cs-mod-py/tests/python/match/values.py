def f(x):
    match x:
        case 0: return "zero"
        case 1 | 2 | 3: return "few"
        case -5: return "minus five"
        case 1.5: return "float"
        case "a" | "b": return "letter"
        case None: return "none"
        case True: return "true"
        case str() as s if len(s) > 5: return f"long {s}"
        case str(s): return f"text {s}"
        case int(n) if n > 100: return f"big {n}"
        case float(): return "a float"
        case _: return "other"
for x in [0, 2, -5, 1.5, "b", None, True, "abcdefg", "xyz", 500, 50, 2.5, [], 1.0, False]:
    print(repr(x), f(x))
class Color:
    RED = 1
    BLUE = "blue"
def c(x):
    match x:
        case Color.RED: return "red"
        case Color.BLUE: return "blue"
        case other: return f"? {other}"
print(c(1), c("blue"), c(3))
def none(x):
    match x:
        case 1: return "one"
print(none(2))
