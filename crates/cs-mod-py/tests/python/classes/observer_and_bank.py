class Event:
    def __init__(self): self.fs = []
    def __iadd__(self, f): self.fs.append(f); return self
    def __isub__(self, f): self.fs.remove(f); return self
    def __call__(self, *a): return [f(*a) for f in self.fs]
class Bank:
    changed = None
    def __init__(self): self.money = {}; self.changed = Event()
    def move(self, who, n):
        new = self.money.get(who, 0) + n
        if new < 0: raise ValueError(f"{who} has only {self.money.get(who, 0)}")
        self.money[who] = new; self.changed(who, new); return new
b = Bank(); seen = []; b.changed += lambda w, n: seen.append((w, n)); f = lambda w, n: print("!", w, n); b.changed += f; b.move("al", 5); b.changed -= f; b.move("al", -2)
try: b.move("al", -9)
except ValueError as e: print(e)
print(seen, b.money)
