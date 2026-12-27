data = [1, 5, 8, 12]
if (n := len(data)) > 3: print("long", n)
print([y for x in data if (y := x * 2) > 9], y); i = 0
while (i := i + 1) < 4: print(i, end=" ")
print(); print((a := 3) + a, any((big := x) > 6 for x in data), big)
def f(): return [(z := v, z ** 2) for v in range(3)], z
print(f())
