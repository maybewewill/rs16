def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: 1 / 0); t(lambda: 1 // 0); t(lambda: 1 % 0); t(lambda: 1.0 / 0); t(lambda: 1.0 // 0); t(lambda: 1.0 % 0); t(lambda: divmod(1, 0)); t(lambda: 0 ** -1); t(lambda: 0.0 ** -1)
t(lambda: int("x")); t(lambda: int("")); t(lambda: int("1.5")); t(lambda: int("9", 8)); t(lambda: float("abc")); t(lambda: float("")); t(lambda: int(None)); t(lambda: float([])); t(lambda: int(float("nan"))); t(lambda: int(float("inf"))); t(lambda: 1 + "a"); t(lambda: "a" + 1); t(lambda: 1 - "a"); t(lambda: 1 << -1); t(lambda: 1.5 & 1); t(lambda: -"a"); t(lambda: 2.0 ** 5000); t(lambda: 10.0 ** 400); t(lambda: pow(2, 3, 0)); t(lambda: int("5", 99)); t(lambda: abs("a")); t(lambda: round("a")); t(lambda: 5()); t(lambda: 1 < "a"); t(lambda: [] < 1); t(lambda: None + 1); t(lambda: ~1.5); t(lambda: 5 @ 5); t(lambda: chr(-1)); t(lambda: ord("ab")); t(lambda: ord(5)); t(lambda: bin(1.5)); t(lambda: max()); t(lambda: max([])); t(lambda: max(1)); t(lambda: sum(5)); t(lambda: sum(["a"]))
