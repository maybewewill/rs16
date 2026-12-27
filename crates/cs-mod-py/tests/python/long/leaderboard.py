"""Sorting, pages, places with ties, and a text table with borders."""
from bisect import insort
from functools import cached_property, reduce, total_ordering
import random


@total_ordering
class Score:
    def __init__(self, name, points, seconds):
        self.name, self.points, self.seconds = name, points, seconds

    def _key(self):
        return -self.points, self.seconds, self.name.lower()

    def __eq__(self, other):
        return self._key() == other._key()

    def __lt__(self, other):
        return self._key() < other._key()

    def __repr__(self):
        return f"<{self.name} {self.points}>"


class Board:
    def __init__(self, scores=()):
        self.scores = []
        for s in scores:
            self.add(s)

    def add(self, score):
        insort(self.scores, score)
        self.__dict__.pop("average", None)

    @cached_property
    def average(self):
        print("(working out)")
        return sum(s.points for s in self.scores) / len(self.scores)

    def places(self):
        place = last = None
        for number, score in enumerate(self.scores, 1):
            if score.points != last:
                place, last = number, score.points
            yield place, score

    def __getitem__(self, key):
        if isinstance(key, slice):
            return self.scores[key]
        if isinstance(key, str):
            return next((s for s in self.scores if s.name == key), None)
        return self.scores[key]

    def pages(self, size):
        for start in range(0, len(self.scores), size):
            yield self[start:start + size]

    def table(self, *columns):
        rows = [[str(c(p, s)) for _, c in columns] for p, s in self.places()]
        heads = [h for h, _ in columns]
        widths = [max(map(len, column)) for column in zip(heads, *rows)]
        line = "+".join("-" * (w + 2) for w in widths)
        yield " | ".join(h.center(w) for h, w in zip(heads, widths))
        yield line
        for row in rows:
            yield " | ".join(c.rjust(w) if c.replace(".", "").isdigit() else c.ljust(w) for c, w in zip(row, widths))


random.seed(2024)
names = ["Ann", "bob", "Cy", "Dee", "eve", "Flo", "Gus"]
board = Board(Score(n, random.randrange(10, 60, 10), round(random.uniform(20, 90), 1)) for n in names)
print("\n".join(board.table(("#", lambda p, s: p), ("name", lambda p, s: s.name), ("points", lambda p, s: s.points),
                            ("time", lambda p, s: f"{s.seconds:.1f}"))))
print(board.average, board.average)
board.add(Score("Zed", 100, 1.0))
print(round(board.average, 3), board[0], board["Cy"], board["nobody"], board[-2:], [len(p) for p in board.pages(3)])
print(max(board.scores), min(board.scores), board[0] <= board[1], reduce(lambda a, b: a + b.points, board, 0))
