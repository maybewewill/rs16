class Down:
    def __init__(self, n): self.n = n
    def __iter__(self): return self
    def __next__(self):
        if self.n <= 0: raise StopIteration
        self.n -= 1; return self.n + 1
class Again:
    def __init__(self, n): self.n = n
    def __iter__(self):
        for i in range(self.n): yield i
d = Down(3); print(list(d), list(d), sum(Down(4)), [x for x in Down(2)], next(Down(5)), max(Down(3))); a = Again(3); print(list(a), list(a), 2 in a, *a, [(x, y) for x in a for y in a][:4]); x, y, z = Down(3); print(x, y, z, list(zip(Down(2), Again(5))), dict(enumerate(Down(2))), sorted(Down(3)), "-".join(str(i) for i in Down(3)), list(map(lambda v: v * 2, Down(2))), any(v == 2 for v in Down(3)))
class Bad:
    def __iter__(self): return 5
try: list(Bad())
except TypeError as e: print(e)
