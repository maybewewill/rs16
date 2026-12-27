import heapq
from itertools import count
class Sched:
    def __init__(self): self.q, self.n, self.now, self.out = [], count(), 0, []
    def after(self, t, f, *a): e = [self.now + t, next(self.n), f, a]; heapq.heappush(self.q, e); return e
    def cancel(self, e): e[2] = None
    def run(self, until):
        while self.q and self.q[0][0] <= until:
            self.now, _, f, a = heapq.heappop(self.q)
            if f: f(*a)
        self.now = until
s = Sched(); s.after(5, s.out.append, "five"); e = s.after(3, s.out.append, "three"); s.after(1, lambda: s.after(1, s.out.append, "two")); s.after(5, s.out.append, "five again"); s.cancel(e); s.run(4); print(s.out, s.now); s.run(10); print(s.out, s.q)
