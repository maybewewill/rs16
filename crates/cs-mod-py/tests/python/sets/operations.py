a, b = {1, 2, 3}, {2, 3, 4}; print(sorted(a | b), sorted(a & b), sorted(a - b), sorted(a ^ b), a <= {1, 2, 3, 4}, a < a, a >= {1}, a.isdisjoint({9}), a == {3, 2, 1}, sorted(a.union(b, [9])), sorted(a.intersection([1, 2])), sorted(a.difference(b)), sorted(a.symmetric_difference(b)), a.issubset(b), a.issuperset({1}))
a.add(5); a.add(5); a.discard(1); a.discard(99); a.update([7, 8]); print(sorted(a), len(a)); a.remove(5); a -= {7}; a |= {10}; a &= {2, 3, 10}; a ^= {2, 11}; print(sorted(a), set(), {1}, type({}).__name__, set("aa"), frozenset([1]), len(set([1, 1.0, True])), sorted(set([3, 1, 2])), a.copy() == a, a.pop() in (3, 10, 11)); a.clear(); print(a, bool(a))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: {1}.remove(2)); t(lambda: set().pop()); t(lambda: {[]}); t(lambda: {1}[0]); t(lambda: {1} + {2}); t(lambda: {1} | [2]); t(lambda: set(5)); t(lambda: frozenset([1]).add(2)); t(lambda: hash({1})); t(lambda: hash(frozenset([1])) == hash(frozenset([1]))); t(lambda: {1} < 5); t(lambda: set().union(5)); t(lambda: {{1}}); t(lambda: {frozenset({1})} == {frozenset({1})})
