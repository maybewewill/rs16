x = 5
del x
try:
    print(x)
except NameError as e:
    print(type(e).__name__, e)

def f():
    y = 1
    del y
    return y

try:
    f()
except UnboundLocalError as e:
    print(e)

def g(a):
    del a
    try:
        a
    except NameError as e:
        print(type(e).__name__)

g(1)
d = {1: 2, 3: 4}
del d[1]
print(d)
l = [1, 2, 3, 4, 5]
del l[0], l[-1]
print(l)
del l[:]
print(l)
