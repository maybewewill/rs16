import random
for s in (1, 5, "abc"):
    random.seed(s); print(random.getrandbits(67), random.getrandbits(100), random.getrandbits(64), random.randint(0, 10**20), random.randint(0,2**40), random.randrange(10**30), random.randrange(2**64), random.randrange(2**64-5), random.randrange(-10**20, 10**20, 7), random.randrange(10**20, 0, -3))
for f in (lambda: random.randint(10**20, 5), lambda: random.randrange(-10**20)):
    try: f()
    except ValueError as e: print(type(e).__name__)
s = {frozenset({1, 2}), 3}; print({1, 2} in s, {1} in s, {3} in {3}); s.discard({9}); s.remove({2, 1}); print(s)
try: s.remove({7})
except KeyError as e: print(e)
print(b"abca".count(97), b"abca".find(98), b"abca".rindex(97), b"ab".find(300) if 0 else 1)
try: b"a".index(98)
except ValueError as e: print(e)
r = range(10); print(r[:-100:-3], r[2:5:-1], r[1:-1:-1], range(9, 0, -2)[2:5:2], slice(1, None, -1).indices(5), slice(-9, 99, 2).indices(5), range(0, 10, 3)[1:], r[::-1], len(r[5:2]))
