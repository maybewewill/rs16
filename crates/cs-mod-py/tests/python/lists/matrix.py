m = [[1, 2, 3], [4, 5, 6]]; print([list(r) for r in zip(*m)], [x for r in m for x in r], [[x * 2 for x in r] for r in m], sum(map(sum, m)), [r[1] for r in m], [m[i][i] for i in range(2)], max(max(r) for r in m))
def mul(a, b): return [[sum(x * y for x, y in zip(r, c)) for c in zip(*b)] for r in a]
print(mul(m, [[1, 0], [0, 1], [1, 1]]))
for r in m: print(" ".join(f"{x:3d}" for x in r))
spiral = []; g = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
while g: spiral += g.pop(0); g = [list(r) for r in zip(*g)][::-1]
print(spiral)
