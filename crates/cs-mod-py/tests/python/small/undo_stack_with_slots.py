class Point:
    __slots__ = "x", "y"
    def __init__(self, x=0, y=0): self.x = x; self.y = y
    def __eq__(self, o): return (self.x, self.y) == (o.x, o.y)
    def __iter__(self): yield self.x; yield self.y
p = Point(1, 2); x, y = p; print(x, y, p == Point(1, 2), [*p], Point.__slots__)
try: p.z = 1
except AttributeError as e: print(e)
