b = b"abc"; print(b, b[0], b[1:], len(b), list(b), b + b"d", b.decode(), b.hex(), bytes([65, 66]), bytes(3), b"a" in b, 97 in b, b == b"abc", b"\n\x00\xff", bytes("é", "utf-8"), b.upper(), b.find(b"c"), b"a,b".split(b","), b.startswith(b"a"), bytes.fromhex("ff00"), b * 2, b.replace(b"a", b"x"), hash(b) == hash(b"abc"))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: b"a" + "b"); t(lambda: b"\xff".decode()); t(lambda: "é".encode("ascii")); t(lambda: bytes([256])); t(lambda: "é".encode("ascii", "ignore")); t(lambda: "é".encode("ascii", "replace")); t(lambda: b"\xff".decode("utf-8", "replace")); t(lambda: b"abc"["a"]); t(lambda: bytes("a"))
