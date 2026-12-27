players = [("al", 10), ("bo", 7), ("cy", 5), ("di", 4), ("ed", 2)]; teams = {"T": [], "CT": []}
for name, skill in sorted(players, key=lambda p: -p[1]):
    team = min(teams, key=lambda t: sum(s for _, s in teams[t])); teams[team].append((name, skill))
print({t: ([n for n, _ in l], sum(s for _, s in l)) for t, l in teams.items()}, abs(sum(s for _, s in teams["T"]) - sum(s for _, s in teams["CT"])))
