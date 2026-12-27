from collections import defaultdict
class Bus:
    def __init__(self): self._h = defaultdict(list)
    def on(self, name, order=0):
        def deco(f): self._h[name].append((order, f)); self._h[name].sort(key=lambda p: p[0]); return f
        return deco
    def fire(self, name, **kw):
        for _, f in self._h.get(name, ()):
            if f(**kw) is False: return "stopped"
        return "done"
bus = Bus()
@bus.on("hit", order=2)
def late(damage, **kw): print("late", damage)
@bus.on("hit", order=1)
def early(damage, who="?"): print("early", damage, who); return damage < 50
print(bus.fire("hit", damage=5), bus.fire("hit", damage=99, who="al"), bus.fire("nothing"), len(bus._h))
