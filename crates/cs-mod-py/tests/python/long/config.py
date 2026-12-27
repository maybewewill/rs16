"""Reads settings with types, defaults and checks, and tells all mistakes at once."""
import json
from typing import Any, Callable


class Setting:
    def __init__(self, default: Any = None, *, check: Callable[[Any], bool] | None = None, help: str = ""):
        self.default, self.check, self.help = default, check, help

    def __set_name__(self, owner, name):
        self.name = name
        owner.settings = {**getattr(owner, "settings", {}), name: self}

    def __get__(self, obj, cls=None):
        return self if obj is None else obj.__dict__.get(self.name, self.default)

    def __set__(self, obj, value):
        wanted = type(self.default)
        if wanted is float and isinstance(value, int) and not isinstance(value, bool):
            value = float(value)
        if self.default is not None and type(value) is not wanted:
            raise TypeError(f"{self.name} must be {wanted.__name__}, not {type(value).__name__}")
        if self.check and not self.check(value):
            raise ValueError(f"{self.name}: {value!r} is not allowed")
        obj.__dict__[self.name] = value


class Config:
    def __init__(self, **values):
        self.problems = []
        for name, value in values.items():
            if name not in self.settings:
                near = [s for s in self.settings if s[0] == name[0]]
                self.problems.append(f"unknown setting {name!r}" + (f", maybe {near[0]!r}?" if near else ""))
                continue
            try:
                setattr(self, name, value)
            except (TypeError, ValueError) as e:
                self.problems.append(str(e))

    def __iter__(self):
        return ((name, getattr(self, name)) for name in self.settings)

    def dump(self, **options):
        return json.dumps(dict(self), **options)


class Zombie(Config):
    speed = Setting(1.25, check=lambda v: 0 < v < 5, help="how fast")
    health = Setting(1000, check=lambda v: v > 0)
    name = Setting("Zombie")
    skins = Setting([])
    night = Setting(False)


class Boss(Zombie):
    health = Setting(9000)
    phases = Setting(3, check=range(1, 6).__contains__)


text = '{"speed": 2, "health": -5, "nmae": "x", "skins": ["a", "b"], "night": 1}'
z = Zombie(**json.loads(text))
print(*z.problems, sep="\n")
print(z.dump())
b = Boss(name="King", phases=9)
print(b.problems, b.health, b.phases, list(Boss.settings), type(Boss.speed).__name__, Zombie.speed.help)
print(b.dump(indent=2, sort_keys=True))
print(json.loads(b.dump()) == dict(b), z.speed, vars(b))
