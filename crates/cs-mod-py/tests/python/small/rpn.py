import operator
OPS = {"+": operator.add, "-": operator.sub, "*": operator.mul, "/": operator.truediv}
def rpn(t):
    s = []
    for w in t.split():
        if w in OPS: b, a = s.pop(), s.pop(); s.append(OPS[w](a, b))
        else: s.append(float(w))
    return s.pop()
print(rpn("3 4 + 2 *"), rpn("5 1 2 + 4 * + 3 -")); 
try: rpn("+")
except IndexError as e: print(e)
