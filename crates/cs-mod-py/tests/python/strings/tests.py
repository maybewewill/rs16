for s in ("abc", "ABC", "123", "a1", " ", "", "Abc", "1.5", "Hello World", "é", "a_b", "½", "²"):
    print(repr(s), s.isalpha(), s.isdigit(), s.isalnum(), s.isspace(), s.isupper(), s.islower(), s.istitle(), s.isidentifier(), s.isnumeric(), s.isdecimal(), s.isascii())
print("abc".startswith("ab"), "abc".startswith(("x", "a")), "abc".endswith("c"), "abc".endswith(("b", "z")), "abc".startswith("b", 1), "abc".startswith(""), "keyword" > "key", "a" < "b" < "c", "Z" < "a", "10" < "9")
