table = str.maketrans("abc", "xyz"); print("aabbcc-d".translate(table), "hello".translate(str.maketrans({"l": "L", "o": None})), "abc".translate({97: "1", 98: 50}), "a-b".translate(str.maketrans("", "", "-")))
print("abc".removeprefix("a"), "abc".removesuffix("c"), "abc".removeprefix("x"), max("hello"), min("hello"), sorted("hello"), set("aab") == {"a", "b"}, list("abc"), tuple("ab"), "abc" * 0, 3 * "ab", "a" "b", "ab" == "ab", "abc".index("c"), "banana".count("an"), "aaa".count("aa"), "abc".find("c", 1), "abcabc".find("a", 1), "abcabc".rfind("a", 0, 3))
for i, c in enumerate("ab"): print(i, c, end=" ")
print("a%sb" % "-", str("x"), "x".join(["1"]), "".join(str(i) for i in range(5)), "abc" < "abd", "a" in "", "" in "a")
