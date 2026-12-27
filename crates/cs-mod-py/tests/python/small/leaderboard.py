stats = {"al": dict(k=10, d=2), "bo": dict(k=10, d=5), "cy": dict(k=3, d=0)}
def ratio(s): return s["k"] / max(1, s["d"])
top = sorted(stats.items(), key=lambda p: (p[1]["k"], -p[1]["d"]), reverse=True)
for i, (n, s) in enumerate(top, 1): print(f"#{i} {n:5s} {s['k']:3d}/{s['d']:<3d} {ratio(s):.2f} {'*' * s['k']}")
print(max(stats, key=lambda n: ratio(stats[n])), [n for n, _ in top], sum(s["k"] for s in stats.values()))
