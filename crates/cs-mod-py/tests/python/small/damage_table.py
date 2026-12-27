from collections import Counter, defaultdict
hits = [("al", "bo", 30, "ak"), ("al", "bo", 80, "ak"), ("cy", "al", 27, "usp"), ("al", "cy", 100, "awp"), ("bo", "al", 50, "ak")]
dealt, taken, guns = Counter(), Counter(), defaultdict(Counter)
for who, whom, n, gun in hits: dealt[who] += n; taken[whom] += n; guns[who][gun] += 1
for name, n in dealt.most_common(): print(f"{name:<4}{n:>5}{taken[name]:>5}{n - taken[name]:>+6}  {', '.join(f'{g}:{c}' for g, c in guns[name].most_common())}")
print(dealt.total(), dict(taken - dealt), (dealt & taken).most_common(1), max(guns, key=lambda w: len(guns[w])))
