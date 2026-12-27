print(list(map(str.upper, ["a", "b"])), list(map(str.strip, [" a ", "b "])))
print(sorted(["b", "A", "c"], key=str.lower), str.join("-", ["a", "b"]))
print(str.split("a b"), str.lower("AB"))
l = []
list.append(l, 5)
print(l, int.__add__(1, 2), str.__len__("abc"), dict.get({1: 2}, 1))
f = "abc".upper
print(f(), max(["aa", "b"], key=len))
print(callable(f), callable(str), callable(5), callable("a"))
