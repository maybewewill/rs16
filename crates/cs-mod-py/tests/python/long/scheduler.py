"""Generators as small tasks that wait for each other, with a clock of our own."""
import heapq
from contextlib import contextmanager
from dataclasses import dataclass, field
from itertools import count


@dataclass(order=True)
class Entry:
    when: float
    order: int
    task: object = field(compare=False)
    value: object = field(compare=False, default=None)


class Loop:
    def __init__(self):
        self.now = 0.0
        self._queue = []
        self._order = count()
        self.log = []

    def spawn(self, generator, delay=0.0, value=None):
        heapq.heappush(self._queue, Entry(self.now + delay, next(self._order), generator, value))
        return generator

    def run(self, until=float("inf")):
        while self._queue and self._queue[0].when <= until:
            entry = heapq.heappop(self._queue)
            self.now = entry.when
            try:
                delay = entry.task.send(entry.value)
            except StopIteration as stop:
                self.say(f"{entry.task.__name__} finished with {stop.value!r}")
            except Exception as e:
                self.say(f"{entry.task.__name__} failed: {type(e).__name__}: {e}")
            else:
                self.spawn(entry.task, delay, self.now)

    def say(self, text):
        self.log.append(text)
        print(f"[{self.now:5.1f}] {text}")


loop = Loop()


@contextmanager
def held(name):
    loop.say(f"take {name}")
    try:
        yield name
    finally:
        loop.say(f"give {name}")


def bomb(seconds):
    with held("bomb"):
        while seconds > 0:
            loop.say(f"beep {seconds}")
            yield 1.5
            seconds -= 1
    return "boom"


def walker(steps):
    woke = None
    for step in range(steps):
        woke = yield 0.5 * (step + 1)
    return round(woke, 2)


def broken():
    yield 2
    raise ValueError("oops")


loop.spawn(bomb(3))
loop.spawn(walker(3), delay=0.25)
loop.spawn(broken())
loop.run(until=3)
print("-- pause", len(loop._queue), "left")
loop.run()
print(len(loop.log), loop.now)
