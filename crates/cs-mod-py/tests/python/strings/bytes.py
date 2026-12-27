b = b"hello"
print(b, b[0], b[1:3], len(b), list(b"ab"), b"a" + b"b", b * 2, b"l" in b, 104 in b)
print("héllo".encode(), "héllo".encode("utf-8").decode("utf-8"), "abc".encode("ascii"), bytes([65, 66]), bytes(3), bytes("é", "utf-8"))
print(b"a,b".split(b","), b" a ".strip(), b"abc".replace(b"b", b"x"), b"-".join([b"a", b"b"]), b"abc".find(b"c"), b"Abc".upper(), b"Abc".lower())
print(b"\x00\xff'".hex(), bytes.fromhex("00ff 41"), b"\x00\xff'", b"a" == "a", b"a" == b"a", b"a" < b"b", hash(b"a") == hash(b"a"))
print({b"k": 1}[b"k"], isinstance(b, bytes), type(b), bool(b""), b"abc".startswith(b"ab"), b"\n\t\\")
print((1000).to_bytes(4, "big"), (1000).to_bytes(2, "little"), int.from_bytes(b"\x03\xe8", "big"), int.from_bytes(b"\xff\xff", "little", signed=True), (-2).to_bytes(2, "big", signed=True))
print("é".encode("latin-1"), b"\xe9".decode("latin-1"), "a\u20ac".encode("ascii", "replace"), "a\u20ac".encode("ascii", "ignore"), b"a\xff".decode("utf-8", "replace"))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: b"a" + "b")
t(lambda: bytes([256]))
t(lambda: bytes("a"))
t(lambda: b"abc"[9])
t(lambda: (300).to_bytes(1, "big"))
t(lambda: (-1).to_bytes(1, "big"))
