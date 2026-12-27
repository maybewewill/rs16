from itertools import cycle, islice
maps = ["dust2", "aztec", "inferno"]; c = cycle(maps); print([next(c) for _ in range(5)])
def after(m, played=()): i = maps.index(m); return next((x for x in maps[i + 1:] + maps[:i] if x not in played), None)
print(after("dust2"), after("inferno"), after("dust2", ["aztec"]), after("dust2", maps)); text = "de_dust2 min 4\n# off\ncs_office max 10\n\nde_train"; print([(p[0], dict(zip(p[1::2], map(int, p[2::2])))) for l in text.splitlines() if (p := l.split()) and not l.startswith("#")])
