data = [1, 5, 8, 3]
if (n := len(data)) > 3:
    print("many", n)
print([y for x in data if (y := x * 2) > 5], y)
while (item := data.pop()) != 5:
    print(item)
print(item)
print((a := 3) + a)
def f(x):
    return (z := x + 1) * z
print(f(3))
