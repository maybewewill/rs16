def read(lines):
    for l in lines:
        l = l.strip()
        if l: yield l
def parse(rows):
    for r in rows:
        k, _, v = r.partition("=")
        yield k, int(v)
def running(items):
    total = 0
    for k, v in items:
        total += v
        yield k, total
print(list(running(parse(read(["a=1", "", " b=2 ", "c=3"])))), dict(parse(read(["x=5"]))))
def primes():
    found = []
    n = 2
    while True:
        if all(n % p for p in found):
            found.append(n); yield n
        n += 1
def take(n, it):
    for _, x in zip(range(n), it): yield x
print(list(take(10, primes())))
def chunks(l, n):
    for i in range(0, len(l), n): yield l[i:i + n]
print(list(chunks(list(range(7)), 3)), [sum(c) for c in chunks([1, 2, 3, 4], 2)])
class Tree:
    def __init__(self, v, *kids): self.v, self.kids = v, kids
    def __iter__(self):
        yield self.v
        for k in self.kids: yield from k
print(list(Tree(1, Tree(2, Tree(3)), Tree(4))), sum(Tree(1, Tree(5))))
def scheduler(tasks):
    from collections import deque
    q = deque(tasks); out = []
    while q:
        t = q.popleft()
        try:
            out.append(next(t)); q.append(t)
        except StopIteration: pass
    return out
def task(n, k):
    for i in range(k): yield f"{n}{i}"
print(scheduler([task("a", 2), task("b", 3), task("c", 1)]))
def reader():
    buf = []
    while True:
        line = yield len(buf)
        if line is None: break
        buf.append(line)
    return buf
def collect():
    r = yield from reader()
    yield r
c = collect(); next(c); c.send("a"); print(c.send("b"), c.send(None))
