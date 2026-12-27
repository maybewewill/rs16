import re
def tokens(s): return re.findall(r"\d+\.?\d*|[-+*/()^]", s)
def calc(s):
    t = tokens(s)
    def atom():
        x = t.pop(0)
        if x == "(": v = add(); t.pop(0); return v
        if x == "-": return -atom()
        return float(x)
    def power(): v = atom(); return v ** (t.pop(0) and power()) if t and t[0] == "^" else v
    def mul():
        v = power()
        while t and t[0] in "*/": v = v * power() if t.pop(0) == "*" else v / power()
        return v
    def add():
        v = mul()
        while t and t[0] in "+-": v = v + mul() if t.pop(0) == "+" else v - mul()
        return v
    return add()
for s in ("1 + 2 * 3", "(1 + 2) * 3", "2 ^ 3 ^ 2", "-4 / (3 - 1)", "10 - 4 - 3"): print(s, "=", f"{calc(s):g}")
