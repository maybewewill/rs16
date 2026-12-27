g = {(1, 0), (1, 1), (1, 2)}
def step(g):
    n = {}
    for x, y in g:
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                if dx or dy: n[x + dx, y + dy] = n.get((x + dx, y + dy), 0) + 1
    return {c for c, k in n.items() if k == 3 or k == 2 and c in g}
for _ in range(3):
    print("\n".join("".join("#" if (x, y) in g else "." for x in range(3)) for y in range(3)), len(g)); g = step(g)
