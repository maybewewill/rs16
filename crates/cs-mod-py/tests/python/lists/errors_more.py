def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
l = [1, 2]
def setitem(): l[5] = 1
def delitem(): del l[5]
def slicestr(): l["a":]
t(lambda: l[2]); t(lambda: l["a"]); t(lambda: l[1.0]); t(setitem); t(delitem); t(lambda: l.pop(9)); t(lambda: [].pop()); t(lambda: l.remove(9)); t(lambda: l.index(9)); t(lambda: l + (1,)); t(lambda: l + 1); t(lambda: l * "a"); t(lambda: l()); t(lambda: l.nothing); t(slicestr); t(lambda: l < (1,)); t(lambda: l.append()); t(lambda: l.append(1, 2)); t(lambda: list(5)); t(lambda: list(1, 2)); t(lambda: [1, 2, 3].insert(1)); t(lambda: l * 1.5); t(lambda: l.extend(5)); t(lambda: [1][True]); t(lambda: l.sort(5)); t(lambda: len(5)); t(lambda: iter(5)); t(lambda: hash([])); t(lambda: l[None])
