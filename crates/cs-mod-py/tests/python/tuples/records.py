def bounds(l): return min(l), max(l)
lo, hi = bounds([3, 1, 2]); print(lo, hi, bounds([1])); r = bounds([5, 6]); print(r, r[0], type(r).__name__); pts = [(1, 2), (3, 4)]
for x, y in pts: print(x + y, end=" ")
for i, (x, y) in enumerate(pts, 1): print(i, x, y, end=" ")
print(dict(pts), list(zip(*pts)), sorted(pts, key=lambda p: -p[1]), [x for x, _ in pts], (1, "a") == (1, "a"), (1, 2) != (1, 2), ((1, 2), 3)[0][1])
