def counter():
    n = 0
    def bump():
        nonlocal n
        n += 1
        return n
    return bump

a, b = counter(), counter()
print(a(), a(), b(), a())

def broken():
    n = 0
    def bump():
        n += 1
        return n
    return bump

try:
    broken()()
except UnboundLocalError as e:
    print(e)

def late():
    def inner():
        return value
    try:
        inner()
    except NameError as e:
        print(type(e).__name__, e)
    value = 3
    return inner()

print(late())

funcs = [lambda: i for i in range(3)]
print([f() for f in funcs])
funcs = [lambda i=i: i for i in range(3)]
print([f() for f in funcs])

def outer():
    x = 1
    def middle():
        def inner():
            nonlocal x
            x += 10
        inner()
        return x
    return middle(), x

print(outer())
