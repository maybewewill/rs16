def memo(f):
    cache = {}
    def w(*a):
        if a not in cache: cache[a] = f(*a)
        return cache[a]
    w.cache = cache; return w
@memo
def ways(n): return 1 if n < 2 else ways(n - 1) + ways(n - 2)
print(ways(50), len(ways.cache)); 
@memo
def lcs(a, b): return "" if not a or not b else lcs(a[1:], b[1:]) and a[0] + lcs(a[1:], b[1:]) or a[0] if a[0] == b[0] else max(lcs(a[1:], b), lcs(a, b[1:]), key=len)
print(lcs("kitten", "sitting")); 
def edit(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        last, row[0] = row[0], i
        for j, y in enumerate(b, 1): last, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, last + (x != y))
    return row[-1]
print(edit("kitten", "sitting"), edit("", "abc"), edit("same", "same"))
