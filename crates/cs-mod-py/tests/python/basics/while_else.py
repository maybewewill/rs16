n = 0
while n < 5:
    n += 1
    if n == 2: continue
    if n == 4: break
    print(n, end=" ")
else:
    print("not here")
while n: n -= 1
else: print("done", n)
for i in range(3):
    for j in range(3):
        if j == 1: break
        print(i, j, end=";")
    else: print("no break")
else: print("\nouter")
for x in []: pass
else: print("empty", "x" in globals() if False else "")
