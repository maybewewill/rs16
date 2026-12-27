def task(name, n):
    for i in range(n): print(name, i, end="; "); yield
def run(*tasks):
    q = list(tasks)
    while q:
        t = q.pop(0)
        try: next(t); q.append(t)
        except StopIteration: pass
run(task("a", 3), task("b", 1), task("c", 2)); print()
def printer():
    try:
        while True: line = yield; print(f"[{line}]", end="")
    finally: print("bye")
def upper(target):
    next(target)
    try:
        while True: target.send((yield).upper())
    finally: target.close()
u = upper(printer()); next(u); u.send("ab"); u.send("c"); u.close()
