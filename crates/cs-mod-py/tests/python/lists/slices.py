l = list(range(10))
l[2:4] = ["a", "b", "c"]; print(l)
l[1:1] = [100]; print(l)
l[::3] = "wxyz"; print(l)
del l[1:3]; print(l)
del l[::2]; print(l)
l[:] = [1]; print(l)
l[5:] = [2, 3]; print(l)
l[-2:] = []; print(l)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
def assign():
    l = [1, 2, 3, 4]
    l[::2] = [1]
t(assign)
def assign():
    l = [1, 2, 3, 4]
    l[0:1] = 5
t(assign)
def assign():
    l = [1, 2, 3, 4]
    l[9] = 5
t(assign)
def assign():
    l = [1, 2, 3, 4]
    del l[9]
t(assign)
t(lambda: [1, 2][::0])
t(lambda: [1, 2]["a":])
print(slice(1, 2), slice(1, 10, 2).indices(5), [1, 2, 3][slice(1, None)], (1, 2, 3)[1:], "abc"[-2:])
print(list(range(10))[8:2:-2], list(range(5))[-100:100], list(range(5))[3:1])
