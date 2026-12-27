g = [[r * 3 + c for c in range(3)] for r in range(3)]; print(g, [r[1] for r in g], [g[i][i] for i in range(3)], list(map(list, zip(*g))), [r[::-1] for r in g], [list(r) for r in zip(*g[::-1])], sum(map(sum, g)), max(map(max, g)), [x for r in g for x in r if x % 2]); g[1][1] = "x"; g[0], g[2] = g[2], g[0]; print("\n".join(" ".join(str(c).rjust(2) for c in r) for r in g)); 
def near(g, x, y): return [g[j][i] for j in range(max(0, y - 1), min(len(g), y + 2)) for i in range(max(0, x - 1), min(len(g[0]), x + 2)) if (i, j) != (x, y)]
print(near(g, 0, 0), near(g, 1, 1), len(near(g, 2, 1))); a = [[]] * 2; a[0].append(1); b = [[] for _ in range(2)]; b[0].append(1); print(a, b, a[0] is a[1])
def rot(m): return [list(r) for r in zip(*m[::-1])]
def spiral(m): return m and [*m.pop(0)] + spiral([list(r) for r in zip(*m)][::-1])
print(rot([[1, 2], [3, 4]]), spiral([[1, 2, 3], [4, 5, 6], [7, 8, 9]]))
