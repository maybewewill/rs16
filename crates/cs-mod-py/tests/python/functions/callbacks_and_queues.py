queue = []
def later(f, *a, **k): queue.append((f, a, k))
def run():
    while queue: f, a, k = queue.pop(0); f(*a, **k)
def tell(who, text="hi"): print(who, text)
later(tell, "bob"); later(tell, "al", text="yo"); later(lambda: later(tell, "late")); run(); hooks = {"spawn": [], "death": []}
def on(event): return hooks[event].append
on("spawn")(lambda p: print("spawned", p)); on("spawn")(lambda p: p == "stop"); 
def fire(event, *a): return any([bool(h(*a)) for h in hooks[event]])
print(fire("spawn", "x"), fire("spawn", "stop"), fire("death"))
