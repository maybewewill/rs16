//! The objects of the game with the ways of Python: as keys, in classes, generators and `with`.

mod bench;

use bench::said;

const KEYS: &str = r#"
from dataclasses import dataclass, field
from collections import defaultdict, Counter
from contextlib import contextmanager
from enum import Enum
from cs16 import Player

@dataclass
class Info:
    player: Player
    kills: int = 0
    names: list[str] = field(default_factory=list)

class State(Enum):
    ALIVE = 1
    DEAD = 2

def living():
    for p in mod.players():
        if p.alive:
            yield p

@contextmanager
def without_gravity(p):
    old = p.gravity
    p.gravity = 0.25
    try:
        yield p
    finally:
        p.gravity = old

@mod.timer(2.0, repeat=False)
def work():
    a, b = Player(0), Player(1)
    again = Player(0)
    score = {a: 1}
    score[again] += 5
    score[b] = 2
    note(score[a], len(score), a == again, a != b, a in score, Player(2) in score)
    note(len({a, b, again}), {a} == {again}, hash(a) == hash(again))
    d = defaultdict(list)
    for p in mod.players():
        d[p].append(p.slot)
    note(sorted(d.values()), Counter([a, again, b])[a])
    note({p.slot for p in d} == {0, 1, 2}, {(a, "x"): 1}[again, "x"])
    infos = {p: Info(p) for p in mod.players()}
    infos[again].kills += 3
    note(infos[a].kills, infos[a] == Info(a, 3), infos[b].names)
    state = {p: State.ALIVE if p.alive else State.DEAD for p in mod.players()}
    note(state[a].name, sum(s is State.ALIVE for s in state.values()))
    crowd = living()
    note(next(crowd) == a, next(crowd).slot, len(list(crowd)), next(crowd, None))
    with without_gravity(a) as p:
        note(round(p.gravity, 2))
    note(round(a.gravity, 2))
    try:
        with without_gravity(a):
            raise ValueError("out")
    except ValueError as e:
        note(e, round(a.gravity, 2))
    order = sorted(mod.players(), key=lambda p: -p.slot)
    note([p.slot for p in order], max(mod.players(), key=lambda p: p.slot).slot)
    match a:
        case Player(slot=0, alive=alive):
            note("first", alive)
    note(isinstance(a, Player), type(a) == Player, type(a).__name__, f"{a.name!r:.3}{a.health:>4}")
"#;

#[test]
fn players_are_keys_and_go_through_classes_and_generators() {
    let seen = said(&[("keys", KEYS)], 3, 2.5);
    let want = [
        "6 2 True True True False",
        "2 True True",
        "[[0], [1], [2]] 2",
        "True 1",
        "3 True []",
        "ALIVE 3",
        "True 1 1 None",
        "0.25",
        "1.0",
        "out 1.0",
        "[2, 1, 0] 2",
        "first True",
        "True True Player",
    ];
    let whole = seen.join("\n");
    let mut rest = whole.as_str();
    for part in want {
        let at = rest
            .find(part)
            .unwrap_or_else(|| panic!("no {part:?} in {whole}"));
        rest = &rest[at + part.len()..];
    }
}

const CALLBACKS: &str = r#"
from functools import partial
from cs16 import Player

class Counter:
    def __init__(self):
        self.n = 0
    def __call__(self):
        self.n += 1
        note("called", self.n)
    def tick(self, who="nobody"):
        note("tick", who)
    @staticmethod
    def still():
        note("static")
    @classmethod
    def of(cls):
        note(cls.__name__)

c = Counter()

def say(a, b=0):
    note("say", a, b)

def steps():
    n = 0
    while True:
        n += 1
        yield n

count = steps()
letters = ["a", "b"]

@mod.timer(0.1, repeat=False)
def start():
    mod.set_timer(0.1, c)
    mod.set_timer(0.2, c.tick, arg=7)
    mod.set_timer(0.3, partial(c.tick, "me"))
    mod.set_timer(0.4, partial(say, 1, b=2))
    mod.set_timer(0.5, Counter.still)
    mod.set_timer(0.6, Counter.of)
    mod.set_timer(0.7, lambda: say(next(count), next(count)))
    mod.set_timer(0.8, lambda: say(next(count)))
    mod.set_timer(0.9, print)
    mod.after(0.9, letters.clear)
    mod.after(1.0, partial(letters.append, "z"))
    mod.after(1.1, partial(print, "printed"))
    mod.after(1.2, lambda: say(letters))
"#;

#[test]
fn everything_that_can_be_called_can_be_called_back() {
    let seen = said(&[("calls", CALLBACKS)], 1, 2.0).join("\n");
    let want = [
        "called 1",
        "tick 7",
        "tick me",
        "say 1 2",
        "static",
        "Counter",
        "say 1 2",
        "say 3 0",
        "say ['z'] 0",
    ];
    assert!(!seen.contains("error"), "{seen}");
    let mut rest = seen.as_str();
    for part in want {
        let at = rest
            .find(part)
            .unwrap_or_else(|| panic!("no {part:?} in {seen}"));
        rest = &rest[at + part.len()..];
    }
}
