start = 800; rounds = [("win", 3), ("loss", 1), ("loss", 0), ("win", 5)]; streak = 0; money = start; log = []
for result, kills in rounds:
    streak = 0 if result == "win" else streak + 1
    money = min(16000, money + (3250 if result == "win" else 1400 + 500 * (streak - 1)) + kills * 300); log.append(money)
print(log, sum(log) / len(log), f"${money:,}")
