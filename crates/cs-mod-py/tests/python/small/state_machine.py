from enum import Enum, auto
class S(Enum): WARMUP = auto(); LIVE = auto(); OVER = auto()
class Game:
    moves = {S.WARMUP: {"start": S.LIVE}, S.LIVE: {"win": S.OVER, "reset": S.WARMUP}, S.OVER: {"reset": S.WARMUP}}
    def __init__(self): self.state = S.WARMUP; self.log = []
    def send(self, what):
        new = self.moves[self.state].get(what)
        if new is None: raise ValueError(f"{what} not allowed in {self.state.name}")
        getattr(self, f"leave_{self.state.name.lower()}", lambda: None)(); self.log.append((self.state.name, new.name)); self.state = new; return self
    def leave_live(self): self.log.append("left live")
g = Game().send("start").send("win"); print(g.state, g.log)
try: g.send("start")
except ValueError as e: print(e)
print(g.send("reset").state is S.WARMUP)
