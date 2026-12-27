def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: "abc".index("z"))
t(lambda: "abc".split(""))
t(lambda: "abc".join([1, 2]))
t(lambda: "abc".join(5))
t(lambda: "abc".foo)
t(lambda: "abc".upper(1))
t(lambda: "abc".replace("a"))
t(lambda: "abc"[5])
t(lambda: "abc"["a"])
t(lambda: "abc"[1.5])
t(lambda: "abc".center("a"))
t(lambda: "abc".center(10, "ab"))
t(lambda: "abc".startswith(5))
t(lambda: "abc".startswith(["a"]))
t(lambda: "abc".strip(5))
t(lambda: "abc".count(5))
t(lambda: "abc" * "a")
t(lambda: "abc" * 1.5)
t(lambda: 5 in "abc")
t(lambda: "abc" - "a")
t(lambda: "abc"())
t(lambda: "a".encode("nothing"))
t(lambda: "é".encode("ascii"))
t(lambda: b"\xff".decode())
t(lambda: "abc".removeprefix(5))
t(lambda: str.lower(5))
t(lambda: str.join(",", 5))
def item():
    s = "abc"
    s[0] = "x"
t(item)
def dele():
    s = "abc"
    del s[0]
t(dele)
