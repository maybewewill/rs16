def pct(a, b): return f"{a / b:.1%}" if b else "-"
shots = {"ak47": (30, 9), "awp": (5, 4), "knife": (0, 0)}
for gun, (fired, hit) in sorted(shots.items(), key=lambda p: p[1][1] / max(p[1][0], 1), reverse=True): print(f"{gun:8}{fired:4d}{hit:4d} {pct(hit, fired):>6}")
print(pct(1, 3), pct(2, 3), f"{sum(h for _, h in shots.values()) / sum(f for f, _ in shots.values()):.2%}", round(2 / 3, 3), f"{1/8:.0%}")
