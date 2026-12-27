"""Entities made of components, systems found by the types they ask for."""
from abc import ABC, abstractmethod
from collections import defaultdict
import math


class Vector:
    __slots__ = ("x", "y")

    def __init__(self, x=0.0, y=0.0):
        self.x, self.y = float(x), float(y)

    def __add__(self, other):
        if not isinstance(other, Vector):
            return NotImplemented
        return Vector(self.x + other.x, self.y + other.y)

    def __mul__(self, k):
        return Vector(self.x * k, self.y * k)

    __rmul__ = __mul__

    def __sub__(self, other):
        return self + -1 * other

    def __abs__(self):
        return math.hypot(self.x, self.y)

    def __eq__(self, other):
        return isinstance(other, Vector) and tuple(self) == tuple(other)

    def __hash__(self):
        return hash(tuple(self))

    def __iter__(self):
        return iter((self.x, self.y))

    def __repr__(self):
        return f"({self.x:g}, {self.y:g})"


class Component:
    registry = {}

    def __init_subclass__(cls, /, key=None, **kwargs):
        super().__init_subclass__(**kwargs)
        cls.key = key or cls.__name__.lower()
        Component.registry[cls.key] = cls

    def __repr__(self):
        inside = ", ".join(f"{k}={v}" for k, v in vars(self).items())
        return f"{type(self).__name__}({inside})"


class Body(Component):
    def __init__(self, place, speed=Vector()):
        self.place, self.speed = place, speed


class Health(Component, key="hp"):
    def __init__(self, amount=100):
        self.amount = amount

    @property
    def alive(self):
        return self.amount > 0


class Burning(Component):
    def __init__(self, damage, seconds):
        self.damage, self.seconds = damage, seconds


class World:
    def __init__(self):
        self.parts = defaultdict(dict)
        self.names = {}
        self.systems = []

    def spawn(self, name, *components):
        number = len(self.names)
        self.names[number] = name
        for c in components:
            self.parts[type(c)][number] = c
        return number

    def having(self, *types):
        first, *others = types
        for number, part in list(self.parts[first].items()):
            rest = [self.parts[t].get(number) for t in others]
            if None not in rest:
                yield number, part, *rest

    def remove(self, number, kind):
        return self.parts[kind].pop(number, None)

    def step(self, dt):
        for system in self.systems:
            system.update(self, dt)


class System(ABC):
    @abstractmethod
    def update(self, world, dt): ...


class Move(System):
    def update(self, world, dt):
        for _, body in world.having(Body):
            body.place += body.speed * dt


class Fire(System):
    def update(self, world, dt):
        for number, health, fire in world.having(Health, Burning):
            health.amount -= fire.damage * dt
            fire.seconds -= dt
            if fire.seconds <= 0 or not health.alive:
                world.remove(number, Burning)
                print(f"  {world.names[number]} {'stops burning' if health.alive else 'burnt down'}")


world = World()
world.systems += [Move(), Fire()]
world.spawn("tree", Body(Vector(5, 5)), Health(30), Burning(20, 10))
world.spawn("player", Body(Vector(), Vector(1, 2)), Health(), Burning(5, 1.5))
world.spawn("ghost", Body(Vector(-1, 0), speed=0.5 * Vector(4, 0)))
for tick in range(4):
    print(f"tick {tick}")
    world.step(0.5)
for number, body in world.having(Body):
    print(world.names[number], body, f"{abs(body.place):.3f}", world.parts[Health].get(number))
print(sorted(Component.registry), Component.registry["hp"] is Health, Vector(1, 2) == Vector(1, 2),
      len({Vector(1, 2), Vector(1, 2), Vector(2, 1)}))
try:
    System()
except TypeError as e:
    print(e)
try:
    Vector(1, 2) + 3
except TypeError as e:
    print(e)
