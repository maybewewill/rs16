class Box:
    def __init__(self, a, b): self.lo = tuple(map(min, a, b)); self.hi = tuple(map(max, a, b))
    def __contains__(self, p): return all(l <= x <= h for l, x, h in zip(self.lo, p, self.hi))
    def __and__(self, o):
        lo, hi = tuple(map(max, self.lo, o.lo)), tuple(map(min, self.hi, o.hi)); return Box(lo, hi) if all(l <= h for l, h in zip(lo, hi)) else None
    @property
    def size(self): return tuple(h - l for l, h in zip(self.lo, self.hi))
    def __repr__(self): return f"Box{self.lo}-{self.hi}"
a, b = Box((0, 0, 0), (10, 10, 5)), Box((20, 5, 5), (5, 20, 0)); print((1, 1, 1) in a, (11, 1, 1) in a, a & b, a & Box((50, 0, 0), (60, 1, 1)), (a & b).size)
