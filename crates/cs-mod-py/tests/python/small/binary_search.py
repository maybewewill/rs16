def find(l, x):
    lo, hi = 0, len(l) - 1
    while lo <= hi:
        mid = (lo + hi) // 2
        if l[mid] == x: return mid
        if l[mid] < x: lo = mid + 1
        else: hi = mid - 1
    return -1
l = list(range(0, 100, 3)); print([find(l, x) for x in (0, 3, 50, 99, 100, -1)], all(find(l, x) == i for i, x in enumerate(l)))
