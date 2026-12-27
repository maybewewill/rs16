print(list(map(str.lower, ["A", "B"])), list(map(str.split, ["a b", "c"])), str.join("-", ["a", "b"]), list.append([], 1), dict.get({"a": 1}, "a"), sorted(["b", "A"], key=str.lower), int.__add__(1, 2), list(map(len, ["a", "bc"])), str.format("{}", 1), float.is_integer(2.0), set.union({1}, {2}), list(filter(str.isdigit, "a1b2")), max(["a", "bcd"], key=len), [].append, "a".upper if False else "")  if False else print("skip addresses")
print(list(map(str.lower, ["A", "B"])), str.join("-", ["a", "b"]), dict.get({"a": 1}, "a"), sorted(["b", "A"], key=str.lower), int.__add__(1, 2), float.is_integer(2.0), sorted(set.union({1}, {2})), list(filter(str.isdigit, "a1b2"))); up = "abc".upper; print(up(), [f() for f in ("a".upper, [1].copy, {"k": 1}.keys)]); l = []; push = l.append; push(1); push(2); print(l)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: str.lower(5)); t(lambda: list.append(5, 1)); t(lambda: str.lower()); t(lambda: dict.get([], 1)); t(lambda: "a".lower(1)); t(lambda: "a".split(5)); t(lambda: "a".join(5)); t(lambda: "a".join([1])); t(lambda: "a".replace("a")); t(lambda: "a".find()); t(lambda: "a".startswith(5)); t(lambda: "a".center("b")); t(lambda: "a".nothing()); t(lambda: "a".count(1)); t(lambda: "a".strip(1)); t(lambda: "abc".index("z")); t(lambda: "a" * -1); t(lambda: "a".encode("nope")); t(lambda: "ab".ljust(5, "xy")); t(lambda: "a"[5]); t(lambda: "a"["b"])
