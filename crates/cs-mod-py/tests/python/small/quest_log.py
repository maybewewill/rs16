class Quest:
    def __init__(self, name, goal, reward=0): self.name, self.goal, self.reward, self.done = name, goal, reward, 0
    def step(self, n=1): was = self.finished; self.done = min(self.goal, self.done + n); return self.finished and not was
    @property
    def finished(self): return self.done >= self.goal
    def __str__(self): return f"[{'x' if self.finished else ' '}] {self.name}: {self.done}/{self.goal}"
q = [Quest("Kill", 3, 500), Quest("Plant", 1, 800)]; money = 0
for what in ["Kill", "Plant", "Kill", "Kill", "Kill", "Nope"]:
    for one in q:
        if one.name == what and one.step(): money += one.reward; print("done", one.name)
print(*q, money, sep="\n"); print(all(x.finished for x in q), sum(x.done for x in q))
