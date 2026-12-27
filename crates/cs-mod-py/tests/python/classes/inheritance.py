class Weapon:
    damage = 10
    def __init__(self, name): self.name = name
    def fire(self): return f"{self.name}: {self.power()}"
    def power(self): return self.damage
class Rifle(Weapon):
    damage = 30
    def __init__(self, name, ammo): super().__init__(name); self.ammo = ammo
    def power(self): return super().power() * 2
class Awp(Rifle):
    def __init__(self): super().__init__("awp", 10)
    def fire(self): self.ammo -= 1; return super().fire().upper()
class Plain(Weapon): pass
for w in (Weapon("knife"), Rifle("ak", 30), Awp(), Plain("x")): print(w.fire(), type(w).__name__, isinstance(w, Rifle), [c.__name__ for c in type(w).__mro__], getattr(w, "ammo", None))
print(issubclass(Awp, Weapon), issubclass(Weapon, Awp), Awp.__bases__[0] is Rifle, Awp.damage, Awp.__base__.__name__, Weapon.__subclasses__()[0].__name__, issubclass(bool, int), issubclass(Awp, (int, Rifle)), isinstance(5, (str, int)), isinstance(None, type(None)))
Weapon.damage = 1; print(Plain("p").fire(), Rifle("r", 1).fire()); Rifle.power = lambda self: 7; print(Awp().fire()); print(Weapon.fire(Rifle("q", 1)))
