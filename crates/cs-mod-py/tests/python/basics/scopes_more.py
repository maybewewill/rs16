x = "global"
def show(): return x
def local(): x = "local"; return show(), x
def change(): global x; x = "changed"; return x
print(show(), local(), change(), x)
def outer():
    n = 0; l = []
    def inc(): nonlocal n; n += 1; l.append(n); return n
    inc(); inc(); return n, l, inc
n, l, inc = outer(); print(n, l, inc(), l)
def bad(): print(count); count = 1
count = 5
for f in (bad, lambda: undefined, lambda: [later for _ in range(1)]):
    try: f()
    except NameError as e: print(type(e).__name__, e)
def bump(): count += 1
try: bump()
except UnboundLocalError as e: print(e)
def deleted(): v = 1; del v; return v
try: deleted()
except UnboundLocalError as e: print(e)
fs = [lambda: i for i in range(3)]; print([f() for f in fs]); fs = [lambda i=i: i for i in range(3)]; print([f() for f in fs])
def free():
    def use(): return later
    try: use()
    except NameError as e: print(e)
    later = 1; return use()
print(free()); i = 100; [i for i in range(3)]; print(i); 
class A: x = 1; y = [x for _ in range(2)] if False else x; z = (lambda: x)()
print(A.z, A.y); 
def shadow(list): return list
print(shadow(5), list("ab")); del count
try: count
except NameError as e: print(e)
