F = {"H": (5, 7, 5), "I": (2, 2, 2)}
for row in range(3): print("".join("".join("#" if F[c][row] >> b & 1 else " " for b in (2, 1, 0)) + " " for c in "HI").rstrip())
