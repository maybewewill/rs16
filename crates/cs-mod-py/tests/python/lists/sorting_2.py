people = [("Bob", 25), ("Alice", 30), ("Carol", 25)]
print(sorted(people), sorted(people, key=lambda p: p[1]), sorted(people, key=lambda p: (-p[1], p[0])), sorted(people, reverse=True), min(people, key=lambda p: p[1]), sorted("bCa", key=str.lower), sorted([3, 1, 2], reverse=True), sorted({"b": 1, "a": 2}), sorted([True, False, 2]), sorted(["10", "9", "1"]), sorted(["10", "9", "1"], key=int), sorted([[2, 1], [1, 5], [1, 2]]))
l = [("a", 2), ("b", 1), ("c", 2), ("d", 1)]; l.sort(key=lambda t: t[1], reverse=True); print(l); l.sort(key=lambda t: t[1]); print(l)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: sorted([1, "a"])); t(lambda: sorted([None, 1])); t(lambda: sorted(5)); t(lambda: sorted([3, 1], key=5)); t(lambda: [2, 1].sort(lambda x: x)); t(lambda: sorted([{}, {}])); t(lambda: sorted([(1, "a"), (1, 2)]))
