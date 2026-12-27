votes = ["de_dust2", "de_aztec", "de_dust2", "cs_office", "de_aztec", "de_dust2"]
count = {m: votes.count(m) for m in sorted(set(votes))}
best = max(count.values()); print(count, [m for m, n in count.items() if n == best])
for place, (m, n) in enumerate(sorted(count.items(), key=lambda x: (-x[1], x[0])), 1): print(f"{place}. {m:<10} {n / len(votes):6.1%}")
