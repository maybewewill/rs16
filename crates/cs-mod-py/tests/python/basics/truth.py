for v in (0, 1, "", "0", [], [0], {}, None, 0.0, -1, (), (0,), set(), range(0), range(1), float("nan")):
    print(repr(v), "yes" if v else "no", end="; ")
print()
print(1 and 2, 0 and 2, 1 or 2, 0 or "x", not 1, not "", None or [] or 0, "a" and "b" and "", 1 < 2 < 3, 1 < 3 < 2, 1 == 1.0 == True)
print([] == False, bool([]) == False, None == False, True + True, True is True, isinstance(True, int))
