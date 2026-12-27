class Bans:
    def __init__(self): self.d = {}; self.now = 0
    def add(self, who, minutes=0, reason="no reason"): self.d[who] = (self.now + minutes * 60 if minutes else None, reason)
    def get(self, who):
        end, why = self.d.get(who, (0, None))
        if why is None: return None
        if end is not None and end <= self.now: del self.d[who]; return None
        return f"{who}: {why}, " + ("for ever" if end is None else f"{(end - self.now) / 60:.0f} min left")
b = Bans(); b.add("al", 5, "cheat"); b.add("bo"); print(b.get("al"), "|", b.get("bo"), "|", b.get("cy")); b.now = 200; print(b.get("al")); b.now = 300; print(b.get("al"), list(b.d))
