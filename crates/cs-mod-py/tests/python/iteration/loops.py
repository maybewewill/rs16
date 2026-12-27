for i in range(3):
    if i == 1: continue
    print(i)
else:
    print("else")
for i in range(3):
    if i == 1: break
else:
    print("not here")
n = 0
while n < 3:
    n += 1
else:
    print("while else", n)
while True:
    n += 1
    if n > 5: break
print(n)
for i in range(2):
    for j in range(3):
        if j == 1: break
        print(i, j)
l = [1, 2, 3, 4]
for x in l:
    if x == 2: l.remove(x)
print(l)
for x in l[:]: l.append(x)
print(l)
for k, v in {"a": 1}.items(): print(k, v)
for a, *b in [(1, 2, 3), (4,)]: print(a, b)
for d in [{}]:
    for d["k"] in range(3): pass
    print(d)
for i in []: pass
print(i)
s = 0
for i in range(1000): s += i
print(s)
