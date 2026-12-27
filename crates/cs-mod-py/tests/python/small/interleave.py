a, b = "ace", "bdf"; print("".join(x + y for x, y in zip(a, b)), [*a, *b], {*a} | {*b} == set("abcdef"), a[::-1] + b[1:], *map("".join, zip(a, b)))
