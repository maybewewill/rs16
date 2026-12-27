def bubble(l):
    l = l[:]
    for i in range(len(l)):
        for j in range(len(l) - 1 - i):
            if l[j] > l[j + 1]: l[j], l[j + 1] = l[j + 1], l[j]
    return l
def quick(l):
    if len(l) <= 1: return l
    p, *rest = l; return quick([x for x in rest if x < p]) + [p] + quick([x for x in rest if x >= p])
def merge(l):
    if len(l) < 2: return l
    m = len(l) // 2; a, b = merge(l[:m]), merge(l[m:]); out = []; i = j = 0
    while i < len(a) and j < len(b):
        if a[i] <= b[j]: out.append(a[i]); i += 1
        else: out.append(b[j]); j += 1
    return out + a[i:] + b[j:]
def search(l, x):
    lo, hi = 0, len(l) - 1
    while lo <= hi:
        mid = (lo + hi) // 2
        if l[mid] == x: return mid
        if l[mid] < x: lo = mid + 1
        else: hi = mid - 1
    return -1
d = [5, 2, 9, 1, 5, 6, -3, 0]; print(bubble(d) == quick(d) == merge(d) == sorted(d), quick(d), search(sorted(d), 6), search(sorted(d), 7))
def perms(l):
    if not l: return [[]]
    return [[x] + p for i, x in enumerate(l) for p in perms(l[:i] + l[i + 1:])]
print(perms([1, 2, 3])); primes = [True] * 30; primes[0] = primes[1] = False
for i in range(2, 6):
    if primes[i]:
        for j in range(i * i, 30, i): primes[j] = False
print([i for i, p in enumerate(primes) if p]); s = []; print([s.append(x) or len(s) for x in "abc"], s)
