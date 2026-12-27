def counter(start=0):
    n = start
    def up(by=1):
        nonlocal n; n += by; return n
    def get(): return n
    return up, get
up, get = counter(5); up(); up(3); print(get(), counter()[0]()); up2, _ = counter(); print(up2(), up2(), get())
def make():
    fs = []
    for i in range(3):
        def f(): return i
        fs.append(f)
    return fs
print([f() for f in make()]); 
def outer():
    x = 1
    def mid():
        y = 2
        def inner(): nonlocal x, y; x += 1; y += 1; return x, y
        return inner() + inner()
    return mid(), x
print(outer()); total = 0
def add(n): global total; total += n; return total
add(5); print(add(6), total); 
def multiplier(n): return lambda x: x * n
print([multiplier(i)(10) for i in range(3)], multiplier("a")(3))
