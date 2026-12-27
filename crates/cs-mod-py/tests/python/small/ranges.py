def ranges(l):
    out = []
    for n in sorted(set(l)):
        if out and n == out[-1][1] + 1: out[-1][1] = n
        else: out.append([n, n])
    return ",".join(str(a) if a == b else f"{a}-{b}" for a, b in out)
print(ranges([1, 2, 3, 7, 9, 10]), ranges([]), ranges([5])); print([x for r in "1-3,7".split(",") for x in (range(int(r.split("-")[0]), int(r.split("-")[-1]) + 1))])
