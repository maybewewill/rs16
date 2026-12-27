def bubble(l):
    l = l[:]
    for i in range(len(l)):
        for j in range(len(l) - 1 - i):
            if l[j] > l[j + 1]: l[j], l[j + 1] = l[j + 1], l[j]
    return l
def quick(l): return l if len(l) < 2 else quick([x for x in l[1:] if x < l[0]]) + [l[0]] + quick([x for x in l[1:] if x >= l[0]])
def merge(l):
    if len(l) < 2: return l
    a, b, out = merge(l[:len(l) // 2]), merge(l[len(l) // 2:]), []
    while a and b: out.append((a if a[0] <= b[0] else b).pop(0))
    return out + a + b
l = [5, 2, 9, 1, 5, 6, -3, 0]; print(bubble(l), quick(l), merge(l), l, bubble([]) == quick([]) == merge([]), all(f(l) == sorted(l) for f in (bubble, quick, merge)))
