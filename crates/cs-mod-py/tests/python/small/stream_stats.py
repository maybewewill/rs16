class Stats:
    def __init__(self): self.n = self.mean = self.m2 = 0
    def add(self, x): self.n += 1; d = x - self.mean; self.mean += d / self.n; self.m2 += d * (x - self.mean)
    @property
    def var(self): return self.m2 / (self.n - 1) if self.n > 1 else 0.0
s = Stats(); [s.add(x) for x in (2, 4, 4, 4, 5, 5, 7, 9)]; print(s.n, s.mean, round(s.var, 6), round(s.var ** 0.5, 6))
