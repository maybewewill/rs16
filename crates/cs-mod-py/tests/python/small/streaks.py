def streaks(s):
    best = now = 0; last = None
    for c in s: now = now + 1 if c == last else 1; last = c; best = max(best, now)
    return best
print([streaks(s) for s in ("", "a", "aab", "abbbcc")]); names = {3: "Triple kill", 5: "Monster kill", 10: "Godlike"}
def title(n): return next((names[k] for k in sorted(names, reverse=True) if n >= k), None)
print([title(n) for n in (1, 3, 4, 5, 12)])
from itertools import groupby
print([(k, len(list(g))) for k, g in groupby("aaabccd")], max((len(list(g)), k) for k, g in groupby("aaabccd")))
