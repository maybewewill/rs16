d = {"x": 1, "y": 2, "z": 3}
for k in d: print(k, end=" ")
for k, v in d.items(): print(k, v, end=" ")
for i, (k, v) in enumerate(d.items()): print(i, k, v, end=" ")
for k in list(d):
    if d[k] == 2: del d[k]
for k in sorted(d, reverse=True): print(k, end=" ")
print(d, [k for k in d if d[k] > 1], {k: v * 2 for k, v in d.items()}); del d["x"]; d["x"] = 0; print(d); d["z"] = 9; print(d)
