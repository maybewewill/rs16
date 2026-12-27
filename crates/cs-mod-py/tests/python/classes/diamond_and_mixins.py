class Base:
    def __init__(self, **kw): print("Base", kw)
    def go(self): return ["Base"]
class Loud(Base):
    def __init__(self, volume=1, **kw): super().__init__(**kw); self.volume = volume; print("Loud")
    def go(self): return ["Loud"] + super().go()
class Fast(Base):
    def __init__(self, speed=1, **kw): super().__init__(**kw); self.speed = speed; print("Fast")
    def go(self): return ["Fast"] + super().go()
class Both(Loud, Fast):
    def go(self): return ["Both"] + super().go()
b = Both(volume=5, speed=9); print(b.go(), b.volume, b.speed, [c.__name__ for c in Both.mro()])
class Json:
    def dump(self): return {k: v for k, v in sorted(vars(self).items()) if not k.startswith("_")}
class Cmp:
    def __eq__(self, o): return type(self) is type(o) and vars(self) == vars(o)
class P(Json, Cmp):
    def __init__(self, x, y): self.x, self.y, self._z = x, y, 0
print(P(1, 2).dump(), P(1, 2) == P(1, 2), P(1, 2) == P(2, 2), P(1, 2) != 5)
try:
    class Bad(Base, Loud): pass
except TypeError as e: print(e)
