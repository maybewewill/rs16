for s in ("ab", "abcdef"):
    print([s.center(5), s.center(4, "*"), s.ljust(5, "."), s.rjust(5), s.zfill(5)])
print("-5".zfill(4), "+5".zfill(4), "5".zfill(0), "a".center(4) + "|", "ab".center(5, "x"), "a\tb".expandtabs(4), "abc".ljust(2))
rows = [("Name", "Score"), ("Alice", 10), ("Bob", 5)]
for name, score in rows: print(f"{name:<8}|{score:>6}")
for name, score in rows: print(str(name).ljust(8) + "|" + str(score).rjust(6))
