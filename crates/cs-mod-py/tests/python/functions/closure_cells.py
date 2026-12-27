# What a function keeps of the one around it.
def outer(a):
    b = [a]

    def inner():
        return a, b

    def plain():
        return 1

    return inner, plain


inner, plain = outer(5)
print(plain.__closure__, outer.__closure__)
print(len(inner.__closure__), type(inner.__closure__).__name__)
print([cell.cell_contents for cell in inner.__closure__])
inner.__closure__[1].cell_contents.append(6)
print(inner())


def counter():
    n = 0

    def up():
        nonlocal n
        n += 1
        return n

    return up


up = counter()
up()
print(up.__closure__[0].cell_contents, up(), up.__closure__[0].cell_contents)


def early():
    def look():
        return late

    cell = look.__closure__[0]
    try:
        cell.cell_contents
    except ValueError as e:
        print("ValueError", e)
    late = 3
    return cell.cell_contents


print(early())
print(type(inner.__closure__[0]).__name__)
