"""Finding ways on a map, with a class for the grid and different searches."""
from collections import deque
from heapq import heappop, heappush
from typing import NamedTuple

MAP = """
##########
#S..#....#
#.#.#.##.#
#.#...#..#
#.#####.##
#......E.#
##########
"""


class Point(NamedTuple):
    x: int
    y: int

    def __add__(self, other):
        return Point(self.x + other[0], self.y + other[1])

    def distance(self, other):
        return abs(self.x - other.x) + abs(self.y - other.y)


class Grid:
    around = [(1, 0), (0, 1), (-1, 0), (0, -1)]

    def __init__(self, text):
        self.rows = text.strip().split("\n")
        self.width, self.height = len(self.rows[0]), len(self.rows)

    def __getitem__(self, point):
        x, y = point
        return self.rows[y][x]

    def __contains__(self, point):
        return 0 <= point.x < self.width and 0 <= point.y < self.height and self[point] != "#"

    def find(self, letter):
        return next(Point(x, y) for y, row in enumerate(self.rows) for x, c in enumerate(row) if c == letter)

    def next_to(self, point):
        return (p for step in self.around if (p := point + step) in self)

    def show(self, path):
        marks = set(path)
        for y, row in enumerate(self.rows):
            print("".join("*" if (x, y) in marks and c == "." else c for x, c in enumerate(row)))


def path_to(end, came):
    path = [end]
    while (before := came[path[-1]]) is not None:
        path.append(before)
    return path[::-1]


def breadth_first(grid, start, end):
    queue, came = deque([start]), {start: None}
    while queue:
        here = queue.popleft()
        if here == end:
            return path_to(end, came), len(came)
        for p in grid.next_to(here):
            if p not in came:
                came[p] = here
                queue.append(p)
    return None, len(came)


def a_star(grid, start, end):
    queue, came, cost = [(0, start)], {start: None}, {start: 0}
    looked = 0
    while queue:
        _, here = heappop(queue)
        looked += 1
        if here == end:
            return path_to(end, came), looked
        for p in grid.next_to(here):
            new = cost[here] + 1
            if new < cost.get(p, float("inf")):
                cost[p], came[p] = new, here
                heappush(queue, (new + p.distance(end), p))
    return None, looked


grid = Grid(MAP)
start, end = grid.find("S"), grid.find("E")
print(start, end, start.distance(end))
for search in breadth_first, a_star:
    path, looked = search(grid, start, end)
    print(f"{search.__name__}: {len(path) - 1} steps, {looked} places looked at")
grid.show(path)
print(path[:3], breadth_first(grid, start, Point(0, 0))[0], [p for p in grid.next_to(start)])
