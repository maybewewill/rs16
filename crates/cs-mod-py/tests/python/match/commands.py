class Dir: UP = "up"; DOWN = "down"
def run(line):
    match line.split():
        case ["quit" | "exit"]: return "bye"
        case ["go", (Dir.UP | Dir.DOWN) as d]: return f"moving {d}"
        case ["go", d]: return f"no way {d}"
        case ["give", who, *things] if things: return f"{who}: {'+'.join(things)}"
        case ["set", key, "=", value]: return {key: value}
        case ["add", *ns] if all(n.isdigit() for n in ns): return sum(map(int, ns))
        case [cmd, *_]: return f"unknown {cmd}"
        case []: return "nothing"
for l in ("quit", "go up", "go left", "give al ak47 vest", "give al", "set a = 5", "add 1 2 3", "add x", ""): print(run(l))
def nested(d):
    match d:
        case {"type": "move", "pos": [x, y]}: return x + y
        case {"type": "chat", "from": {"name": str(n)}, "text": t}: return f"{n}: {t}"
        case {"type": t}: return f"? {t}"
print(nested({"type": "move", "pos": (1, 2)}), nested({"type": "chat", "from": {"name": "al"}, "text": "hi", "z": 1}), nested({"type": "x"}), nested({}))
x = 5
match x:
    case y: print(y, x)
match (1, 2, 3, 4):
    case (a, *_, z): print(a, z)
match "abc":
    case [a, b, c]: print("split?")
    case s: print(s)
