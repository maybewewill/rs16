class Player:
    count = 0
    def __init__(self, name, health=100): self.name, self.health = name, health; Player.count += 1
    def hurt(self, n): self.health = max(0, self.health - n); return self
    def alive(self): return self.health > 0
    def __str__(self): return f"{self.name} ({self.health})"
a, b = Player("al"), Player("bo", 50); a.hurt(30).hurt(20); b.hurt(99); print(a, b, a.alive(), b.alive(), Player.count, a.count, [str(p) for p in (a, b)], f"{a:>12}|" if False else ""); a.team = "CT"; print(a.team, hasattr(b, "team"), getattr(b, "team", "none"), vars(a)); setattr(b, "x", 1); print(b.x); del b.x; print(hasattr(b, "x"), a.__dict__["name"], a.__class__.__name__, type(a) is Player, isinstance(a, Player)); a.count = 9; print(a.count, Player.count, b.count)
