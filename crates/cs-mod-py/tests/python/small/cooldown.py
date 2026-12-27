class Cooldown:
    def __init__(self, wait): self.wait, self.last = wait, {}
    def ready(self, who, now):
        left = self.last.get(who, -self.wait) + self.wait - now
        if left > 0: return False, round(left, 1)
        self.last[who] = now; return True, 0
c = Cooldown(5); print([c.ready(w, t) for w, t in (("a", 0), ("a", 3), ("b", 3), ("a", 5), ("a", 9.95))])
