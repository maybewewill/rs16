def words(s):
    parts = []
    for name, size in (("day", 86400), ("hour", 3600), ("minute", 60), ("second", 1)):
        n, s = divmod(s, size)
        if n: parts.append(f"{n} {name}{'s' * (n != 1)}")
    return ", ".join(parts[:-1]) + (" and " if len(parts) > 1 else "") + parts[-1] if parts else "now"
for s in (0, 1, 60, 3661, 90061, 172800): print(s, words(s))
