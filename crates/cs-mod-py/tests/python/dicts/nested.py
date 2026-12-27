players = {"bob": {"kills": 5, "guns": ["ak"]}, "al": {"kills": 7, "guns": []}}; players["bob"]["kills"] += 1; players["al"]["guns"].append("m4"); print(players, players["bob"]["guns"][0], sum(p["kills"] for p in players.values()))
print(sorted(players, key=lambda n: players[n]["kills"], reverse=True), {n: p["kills"] for n, p in players.items()}, players.get("zed", {}).get("kills", 0)); groups = {}
for w in ["apple", "bob", "cat", "alice", "bee"]: groups.setdefault(w[0], []).append(w)
print(groups); grid = {(x, y): x * y for x in range(2) for y in range(2)}; print(grid, grid[1, 1], (0, 1) in grid); counts = {}
for c in "mississippi": counts[c] = counts.get(c, 0) + 1
print(counts, max(counts, key=lambda c: (counts[c], c))); inv = {}
for k, v in counts.items(): inv.setdefault(v, []).append(k)
print(inv)
