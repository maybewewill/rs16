lines = ["10 al hit", "12 bo miss", "bad", "15 al hit", "20 cy hit"]
def parse(ls):
    for l in ls:
        p = l.split()
        if len(p) == 3: yield int(p[0]), p[1], p[2]
hits = ((t, n) for t, n, w in parse(lines) if w == "hit"); by = {}
for t, n in hits: by.setdefault(n, []).append(t)
print(by); 
def window(it, n):
    l = []
    for x in it:
        l.append(x)
        if len(l) == n: yield tuple(l); l.pop(0)
def chunk(l, n):
    for i in range(0, len(l), n): yield l[i:i + n]
def pairs(l): return zip(l, l[1:])
print(list(window(range(5), 3)), list(chunk("abcdefg", 3)), list(pairs([1, 2, 3])), [b - a for a, b in pairs([1, 4, 9])]); 
def merge(a, b):
    a, b = iter(a), iter(b); x, y = next(a, None), next(b, None)
    while x is not None and y is not None:
        if x <= y: yield x; x = next(a, None)
        else: yield y; y = next(b, None)
    if x is not None: yield x; yield from a
    if y is not None: yield y; yield from b
print(list(merge([1, 4, 6], [2, 3, 7, 8])))
