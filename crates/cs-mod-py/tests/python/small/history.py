class Undo:
    def __init__(self): self.v, self.old, self.new = 0, [], []
    def do(self, v): self.old.append(self.v); self.v = v; self.new.clear(); return self
    def undo(self):
        if self.old: self.new.append(self.v); self.v = self.old.pop()
        return self
    def redo(self):
        if self.new: self.old.append(self.v); self.v = self.new.pop()
        return self
u = Undo().do(1).do(2).do(3); print(u.undo().undo().v, u.redo().v, u.do(9).redo().v, u.old, u.new)
