def f(x):
    match x:
        case []: return "empty"
        case [1]: return "one"
        case [a, b] if a == b: return f"same {a}"
        case [a, b]: return f"two {a} {b}"
        case ["go", direction]: return "never"
        case [first, *rest] if first == "sum": return sum(rest)
        case [1, *_, 9]: return "1..9"
        case [x, [y, z], *_]: return f"nested {x} {y} {z}"
        case (a, b, c): return f"three {a}{b}{c}"
        case [*all]: return f"all {len(all)}"
        case _: return "no list"
for x in [[], [1], (2, 2), [1, 2], ["sum", 1, 2, 3], [1, 5, 6, 9], [0, [1, 2], 3, 4], "ab", [5, 6, 7], [1, 2, 3, 4], {1, 2}, range(2), b"ab", {}]:
    print(x, "->", f(x))
def cmd(line):
    match line.split():
        case ["go", ("north" | "south") as d]: return f"go {d}"
        case ["take", item, *more]: return f"take {item} +{len(more)}"
        case ["quit" | "exit"]: return "bye"
        case [verb, *_]: return f"what is {verb}"
        case []: return "say something"
for l in ["go north", "go up", "take lamp", "take a b c", "exit", "", "dance now"]: print(cmd(l))
