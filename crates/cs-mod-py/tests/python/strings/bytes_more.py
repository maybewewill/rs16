b = b"ab\x00\xff"; print(b, b[0], b[1:3], len(b), list(b), b.hex(), bytes([65, 66]), "é".encode(), "é".encode("latin-1"), b"abc".decode(), bytes(3), b"a" + b"b", b"ab" * 2, b"a" in b"ab", bytes.fromhex("4142"), b"a,b".split(b","), b"abc".upper(), b"abc".find(b"c"), b"x" == "x", b"a" < b"b", b"abc".startswith(b"a"), hash(b"a") == hash(b"a"), {b"k": 1}[b"k"])
for f in (lambda: b"a" + "a", lambda: b"\xff".decode(), lambda: "é".encode("ascii"), lambda: bytes([300]), lambda: bytes("a"), lambda: b"a"[5]):
    try: print(f())
    except Exception as e: print(type(e).__name__, e)
print("é".encode("ascii", "ignore"), "é".encode("ascii", "replace"), b"\xffa".decode("utf-8", "replace") == "\ufffda", b"\xffa".decode("utf-8", "ignore"))
