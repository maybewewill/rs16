grid = [["."] * 5 for _ in range(3)]
for x, y, c in [(0, 0, "S"), (4, 2, "E"), (2, 1, "#")]: grid[y][x] = c
print("\n".join(map("".join, grid))); print([(x, y) for y, r in enumerate(grid) for x, c in enumerate(r) if c != "."])
