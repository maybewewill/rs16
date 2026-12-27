from collections import deque
d = deque([1, 2, 3]); d.append(4); d.appendleft(0); print(d, len(d), d[0], d[-1], d.pop(), d.popleft(), d)
d.rotate(1); print(d); d.rotate(-2); print(d); d.extend([7, 8]); d.extendleft([5, 6]); print(d, 7 in d, d.count(7), d.index(7))
m = deque(maxlen=3)
for i in range(5): m.append(i)
print(m, m.maxlen, list(m)); m.appendleft(9); print(m, deque([1, 2, 3], 2))
d.remove(7); d.insert(1, "x"); d.reverse(); print(d, d.copy() == d, bool(deque()), list(reversed(deque("abc")))); d[0] = "s"; del d[1]; print(d); d.clear(); print(d)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: deque().pop()); t(lambda: deque().popleft()); t(lambda: deque()[0]); t(lambda: deque([1]).remove(5)); t(lambda: deque([1])[0:1]); t(lambda: deque(maxlen=-1)); t(lambda: deque([1]).index(3)); t(lambda: hash(deque()))
print(deque([1]) + deque([2]), deque([1, 2]) == deque([1, 2]), deque([1]) * 2, deque([1]) < deque([2]), [x for x in deque("ab")], sum(deque([1, 2])), deque([1]) == [1])
def change():
    q = deque([1, 2])
    for x in q: q.append(x)
t(change)
