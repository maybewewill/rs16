import heapq
G = {"a": {"b": 7, "c": 3}, "b": {"d": 2}, "c": {"b": 1, "d": 8}, "d": {}}
def path(a, b):
    q, seen = [(0, a, [a])], set()
    while q:
        cost, at, way = heapq.heappop(q)
        if at == b: return cost, way
        if at in seen: continue
        seen.add(at)
        for to, c in G[at].items(): heapq.heappush(q, (cost + c, to, way + [to]))
    return None
print(path("a", "d"), path("d", "a"), path("a", "a"))
from collections import deque
M = ["S.#", "..#", "#.E"]
def steps(m):
    at = next((x, y) for y, r in enumerate(m) for x, c in enumerate(r) if c == "S"); q, seen = deque([(at, 0)]), {at}
    while q:
        (x, y), n = q.popleft()
        if m[y][x] == "E": return n
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            p = x + dx, y + dy
            if 0 <= p[0] < 3 and 0 <= p[1] < 3 and m[p[1]][p[0]] != "#" and p not in seen: seen.add(p); q.append((p, n + 1))
print(steps(M))
