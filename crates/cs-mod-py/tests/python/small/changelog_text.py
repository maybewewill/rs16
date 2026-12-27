notes = """
1.0: first
 - new map
 - bug fixes
1.1: second
 - faster
"""
out, now = {}, None
for line in notes.strip().split("\n"):
    if line.startswith(" -"): out[now].append(line.removeprefix(" -").strip())
    else: now, _, title = line.partition(": "); out[now] = [title]
print(out, max(out, key=lambda v: tuple(map(int, v.split(".")))), [f"{v} ({len(l) - 1})" for v, l in out.items()], (1, 10) > (1, 9), "1.10" > "1.9")
