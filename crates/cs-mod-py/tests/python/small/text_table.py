rows = [("name", "kills", "ratio"), ("al", 12, 1.5), ("bobby", 3, 0.25)]; w = [max(len(str(r[i])) for r in rows) for i in range(3)]
def line(l, m, r): return l + m.join("-" * (n + 2) for n in w) + r
print(line("+", "+", "+"))
for n, r in enumerate(rows):
    print("| " + " | ".join(f"{c:<{k}}" if isinstance(c, str) else f"{c:>{k}}" for c, k in zip(r, w)) + " |")
    if not n: print(line("|", "+", "|"))
print(line("+", "+", "+"))
