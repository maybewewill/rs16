names = ["bob", "bob", "al", "bob"]; seen = {}; out = []
for n in names:
    k = seen[n] = seen.get(n, 0) + 1; out.append(n if k == 1 else f"{n}({k - 1})")
print(out, seen)
