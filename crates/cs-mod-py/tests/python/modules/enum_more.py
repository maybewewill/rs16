from enum import Enum, IntEnum, auto, Flag, StrEnum, unique
class Team(Enum):
    T = 1; CT = 2; SPEC = 3; TERROR = 1
    @property
    def enemy(self): return {Team.T: Team.CT, Team.CT: Team.T}.get(self)
    @classmethod
    def of(cls, s): return cls[s.upper()]
    def __str__(self): return self.name.lower()
print(Team.T, repr(Team.T), Team.T.value, Team(2), Team["CT"], Team.T.enemy, Team.of("ct"), list(Team), len(Team), Team.TERROR is Team.T, Team.T == 1, Team.T in Team, isinstance(Team.T, Team), {Team.T: "x"}[Team(1)], f"{Team.T}", [t.name for t in Team], Team.__members__["TERROR"])
class Lvl(IntEnum): LOW = auto(); MID = auto(); HIGH = 10; TOP = auto()
print(Lvl.LOW, Lvl.TOP.value, Lvl.MID > Lvl.LOW, Lvl.HIGH + 1, sorted([Lvl.HIGH, Lvl.LOW]), Lvl(10).name, f"{Lvl.LOW}", repr(Lvl.LOW), [0, "a", "b"][Lvl.LOW], max(Lvl)); 
class Perm(Flag): R = auto(); W = auto(); X = auto(); RW = R | W
p = Perm.R | Perm.X; print(p, Perm.R in p, Perm.W in p, p & Perm.R, p.value, Perm.RW, ~Perm.R, bool(p & Perm.W), p ^ Perm.X)
class Color(StrEnum): RED = auto(); BLUE = "b"
print(Color.RED, Color.RED == "red", Color.BLUE.upper(), Color("b"))
for f in (lambda: Team(9), lambda: Team["X"], lambda: setattr(Team, "T", 5), lambda: setattr(Team.T, "value", 5), lambda: Team.T < Team.CT, lambda: Team.NOPE):
    try: f()
    except Exception as e: print(type(e).__name__, e)
@unique
class U(Enum): A = 1
class Planet(Enum):
    EARTH = (5.97, 6.37); MARS = (0.64, 3.39)
    def __init__(self, mass, r): self.mass, self.r = mass, r
print(Planet.EARTH.mass, Planet.MARS.value, U.A)
