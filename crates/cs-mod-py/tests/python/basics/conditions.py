for v in (0, 1, "", "a", [], [0], {}, {0: 0}, (), None, 0.0, -1, range(0), set(), "0", False): print(repr(v), "T" if v else "F", not v, end="; ")
print(); print(1 < 2 < 3, 1 < 3 < 2, 1 == 1.0 == True, "a" < "b" < "c", 5 > 3 > 1 != 2, not 1 == 2, 1 in [1] == True)
print(None or "x", 0 or [] or "last", 1 and 2, 0 and 1 / 0, "" or None, [] and 5, not [] and 5); x = 5; print("neg" if x < 0 else "zero" if x == 0 else "pos"); print(x == 5 and "five" or "other")
def side(v): print("eval", v, end=" "); return v
print(side(1) < side(5) < side(3) < side(9)); print(side(0) and side(1), side(0) or side(2)); print(None is None, None == False, [] is [], [] == [], "a" is not None)
if x > 3: 
    if x > 4: print("big")
    else: print("mid")
elif x: print("small")
else: print("zero")
