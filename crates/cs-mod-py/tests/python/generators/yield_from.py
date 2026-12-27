def inner(): x = yield "a"; print("inner", x); yield "b"; return "result"
def outer(): r = yield from inner(); print("r", r); yield from [1, 2]; yield from "xy"; yield from (i for i in range(2)); return r
g = outer(); print(next(g), g.send("hi"), list(g)); 
def flat(x):
    if isinstance(x, (list, tuple)):
        for y in x: yield from flat(y)
    else: yield x
print(list(flat([1, [2, (3, [4])], 5]))); 
def count(n):
    if n: yield n; yield from count(n - 1)
print(list(count(5))); 
def perm(s):
    if len(s) < 2: yield s; return
    for i, c in enumerate(s):
        for p in perm(s[:i] + s[i + 1:]): yield c + p
print(list(perm("abc")), len(list(perm("abcd"))))
