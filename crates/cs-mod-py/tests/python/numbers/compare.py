print(1 < 2 < 3, 1 < 3 < 2, 3 > 2 >= 2 != 1)
print(1 == 1.0 == True, 0 == False, "a" == 1, None == 0)
def f(n):
    print("f", n)
    return n
print(f(1) < f(2) < f(0) < f(9))
print([1, 2] == [1, 2], [1, 2] is [1, 2], (1, 2) == [1, 2])
print([1, 2, 3] < [1, 2, 4], [1, 2] < [1, 2, 0], "abc" < "abd", "Z" < "a", (1, "a") < (1, "b"))
print({1, 2} < {1, 2, 3}, {1, 2} <= {1, 2}, {1, 5} < {1, 2, 3}, {1: 2} == {1: 2.0})
print(max("apple", "pear", "zoo"), min([3, 1, 2]), max([1, 5, 3], key=lambda x: -x))
print(not 1 == 2, not (1 == 1), 1 in [1, 2], 5 not in (1, 2))
print(None is None, None is not None, [] == False, not [])
print(True and "yes" or "no", False or None or 0, 0 and 5, 1 and 5)
