import math
spots = [(0, 0), (100, 0), (0, 100), (500, 500)]; players = [(10, 10), (480, 510)]
def gap(p): return min(math.dist(p, q) for q in players)
print([round(gap(s), 1) for s in spots], max(spots, key=gap), [s for s in spots if gap(s) > 80], sorted(spots, key=gap)[0]); 
def circle(n, r): return [(round(r * math.cos(2 * math.pi * i / n)) + 0, round(r * math.sin(2 * math.pi * i / n)) + 0) for i in range(n)]
print(circle(4, 10), len(set(circle(8, 100))))
