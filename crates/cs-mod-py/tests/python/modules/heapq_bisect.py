import heapq, bisect
h = []
for x in [5, 1, 8, 3, 2]: heapq.heappush(h, x)
print(h, heapq.heappop(h), h, heapq.heappushpop(h, 0), heapq.heapreplace(h, 9), h, [heapq.heappop(h) for _ in range(len(h))])
l = [9, 7, 5, 3, 1, 2, 4]; heapq.heapify(l); print(l, heapq.nsmallest(3, l), heapq.nlargest(2, l), heapq.nlargest(1, ["a", "bbb"], key=len), list(heapq.merge([1, 4], [2, 3])))
q = []; heapq.heappush(q, (2, "b")); heapq.heappush(q, (1, "z")); print(heapq.heappop(q)); 
try:
    heapq.heappop([])
except IndexError as e: print(e)
a = [1, 3, 3, 5]; print(bisect.bisect(a, 3), bisect.bisect_left(a, 3), bisect.bisect_right(a, 0), bisect.bisect(a, 9)); bisect.insort(a, 4); print(a); bisect.insort(a, 2, key=lambda v: v); print(a, bisect.bisect([(1, "a"), (3, "b")], 2, key=lambda t: t[0]))
def grade(s): return "FDCBA"[bisect.bisect([60, 70, 80, 90], s)]
print([grade(s) for s in [33, 60, 77, 90, 100]])
def dijkstra(g, s):
    d = {s: 0}; q = [(0, s)]
    while q:
        c, n = heapq.heappop(q)
        if c > d.get(n, 1e9): continue
        for m, w in g[n].items():
            if c + w < d.get(m, 1e9): d[m] = c + w; heapq.heappush(q, (c + w, m))
    return d
print(dijkstra({"a": {"b": 1, "c": 4}, "b": {"c": 2, "d": 6}, "c": {"d": 3}, "d": {}}, "a"))
