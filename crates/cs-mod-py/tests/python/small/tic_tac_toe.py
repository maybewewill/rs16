W = [(0, 1, 2), (3, 4, 5), (6, 7, 8), (0, 3, 6), (1, 4, 7), (2, 5, 8), (0, 4, 8), (2, 4, 6)]
def win(b): return next((b[i] for i, j, k in W if b[i] != " " and b[i] == b[j] == b[k]), None)
print(win("XXX      "), win("XO XO X  "), win(" " * 9), win("O  XO X O"))
board = list(" " * 9)
for i, m in enumerate([4, 0, 2, 6, 3, 5, 1, 7, 8]):
    board[m] = "XO"[i % 2]
    if win(board): print("winner", win(board)); break
else: print("draw")
print("\n-+-+-\n".join("|".join(board[r:r + 3]) for r in (0, 3, 6)))
