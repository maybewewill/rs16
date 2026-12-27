class Vec:
    def __init__(s, x=0, y=0, z=0): s.x, s.y, s.z = x, y, z
    def __add__(s, o): return Vec(s.x + o.x, s.y + o.y, s.z + o.z)
    def __sub__(s, o): return s + o * -1
    def __mul__(s, k): return Vec(s.x * k, s.y * k, s.z * k) if isinstance(k, (int, float)) else s.x * k.x + s.y * k.y + s.z * k.z
    __rmul__ = __mul__
    def __iter__(s): yield from (s.x, s.y, s.z)
    def __abs__(s): return (s * s) ** 0.5
    def __repr__(s): return "Vec(%g, %g, %g)" % tuple(s)
    def __eq__(s, o): return tuple(s) == tuple(o)
v = Vec(1, 2, 2); print(v + v, v - Vec(1), v * 2, 0.5 * v, v * v, abs(v), v == Vec(1, 2, 2), list(v), sum(v)); x, y, z = v; print(x, y, z)
