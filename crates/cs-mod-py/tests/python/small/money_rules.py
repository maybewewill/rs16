class Wallet:
    MAX = 16000
    def __init__(self, n=800): self._n = 0; self.n = n
    @property
    def n(self): return self._n
    @n.setter
    def n(self, v): self._n = max(0, min(self.MAX, int(v)))
    def pay(self, cost):
        if cost > self.n: raise ValueError(f"needs ${cost - self.n:,} more")
        self.n -= cost; return self
w = Wallet(); w.n += 99999; print(w.n); w.pay(4750); print(w.n); w.n = -5; print(w.n)
try: w.pay(2500)
except ValueError as e: print(e)
print(Wallet(3000).pay(2700).n, Wallet("100").n)
