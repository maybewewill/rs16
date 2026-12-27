def ok(s):
    pairs, st = {")": "(", "]": "[", "}": "{"}, []
    for c in s:
        if c in "([{": st.append(c)
        elif c in pairs and (not st or st.pop() != pairs[c]): return False
    return not st
print([ok(s) for s in ("()", "([]{})", "(]", "((", "")])
