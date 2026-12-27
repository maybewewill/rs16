import math
pattern = [(0, 0), (0, -5), (2, -9), (-3, -12)]; total = [sum(c) for c in zip(*pattern)]; print(total, [tuple(a - b for a, b in zip(p, q)) for p, q in zip(pattern[1:], pattern)], [round(math.hypot(*p), 2) for p in pattern], [round(math.degrees(math.atan2(y, x)), 1) for x, y in pattern[1:]])
def lerp(a, b, t): return a + (b - a) * t
def clamp(v, lo, hi): return max(lo, min(hi, v))
print([lerp(0, 10, t / 4) for t in range(5)], [clamp(v, 0, 1) for v in (-1, 0.5, 2)], [round(1 - (1 - t / 4) ** 3, 4) for t in range(5)])
