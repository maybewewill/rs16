x = "global"

def f():
    x = "f"
    class A:
        y = x
        x = "class"
        z = x
        def m(self):
            return x
    return A.y, A.z, A().m(), A.x

print(f())

class B:
    items = [1, 2, 3]
    doubled = [i * 2 for i in items]
    n = len(items)

print(B.doubled, B.n)
print([x for x in range(3)], x)
print({k: v for k, v in zip("ab", range(2))})

def g():
    global fresh
    fresh = 10

g()
print(fresh)
total = 0
for total in range(4):
    pass
print(total)
if True:
    inside = "seen"
print(inside)
