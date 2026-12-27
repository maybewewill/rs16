print(ascii("é"), repr("é"), chr(233), ord("é"), bin(-5), oct(64), hex(0))
print(divmod(7, 2), round(3.14159, 2), abs(-3.5), pow(2, -1), pow(2, 3, 5), max(1, 2, 3), min("b", "a"), max([], default=0), min([], default=None))
print(getattr([], "append") is not None, hasattr([], "nope"), getattr(5, "nope", "d"))
class A:
    x = 1
a = A(); setattr(a, "y", 2); print(a.y, vars(a), a.__dict__); delattr(a, "y"); print(vars(a))
print(sorted(x for x in dir(a) if not x.startswith("_")))
print("a", "b", sep="-", end="!\n"); print(); print("x", end=""); print("y"); print(1, None, [1], sep="\n"); print("a", "b", sep="")
print(*[1, 2, 3]); print(*[], sep=","); print(*"abc", sep=", ")
print(str(1.0), repr(1.5), str(1e20), repr("a\nb"), str("a\nb"), len("a\nb"))
print("done", flush=True)
print(sum([1, 2], 10), sum((x for x in [1, 2]), start=5), sorted([1, 2], key=None))
print([1, 2].__len__(), (5).__str__(), "a".__eq__("a"), (1).__lt__(2), [1].__contains__(1))
print(__name__ == "__main__")
