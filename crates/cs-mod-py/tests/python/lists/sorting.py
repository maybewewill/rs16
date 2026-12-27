people = [("Bob", 30), ("Al", 25), ("Cy", 30), ("Di", 25)]
print(sorted(people, key=lambda p: p[1]))
print(sorted(people, key=lambda p: (-p[1], p[0])))
print(sorted(people, key=lambda p: p[1], reverse=True))
print(sorted([[2, 1], [1, 5], [1, 2]]), sorted(["b", "B", "a"]), sorted([True, 0, 2.5, -1]))
people.sort(key=lambda p: p[0][::-1]); print(people)
d = {"x": 3, "y": 1, "z": 2}
print(sorted(d, key=d.get), sorted(d.items(), key=lambda kv: kv[1]), max(d, key=d.get), dict(sorted(d.items())))
print(list(reversed([1, 2, 3])), "".join(reversed("abc")), sorted(range(5), key=lambda x: x % 3))
class W:
    def __init__(self, v): self.v = v
    def __lt__(self, other): return self.v < other.v
    def __repr__(self): return f"W{self.v}"
print(sorted([W(3), W(1), W(2)]), min([W(3), W(1)]), max([W(3), W(1)]))
