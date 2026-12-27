for i in range(5):
    if i == 1: continue
    if i == 3: break
    print(i, end=" ")
else: print("no break")
for i in []: pass
else: print("empty else")
n = 10
while n > 0: n -= 3
else: print("while else", n)
while True:
    n += 1
    if n < 3: continue
    break
print(n, i); 
for i, (a, b) in enumerate([(1, 2), (3, 4)], 1): print(i, a + b, end=" ")
for a, *b in [(1, 2, 3), (4,)]: print(a, b, end=" ")
print([(i, j) for i in range(3) for j in range(i)])
for i in range(10, 0, -3): print(i, end=" ")
l = [1, 2, 3, 4]
for x in l[:]:
    if x % 2 == 0: l.remove(x)
print(l); 
for x in l: 
    if len(l) < 5: l.append(x * 10)
print(l); d = {"a": 1, "b": 2}
for k in list(d): 
    if k == "a": del d[k]
print(d)
try:
    for k in d: d[k + "x"] = 1
except RuntimeError as e: print(e)
for x in "ab", "cd": print(x, end=" ")
for d["loop"] in range(3): pass
print(d["loop"]); outer = 0
for i in range(3):
    for j in range(3):
        if j == 1: break
        outer += 1
    else: outer += 100
print(outer, i, j)
