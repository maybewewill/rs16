"""Rounds of a game as a state machine with a table of transitions and listeners."""
from enum import Enum
from functools import wraps


class State(Enum):
    WAITING = "waiting"
    FREEZE = "freeze"
    LIVE = "live"
    OVER = "over"


def transition(source, target):
    def decorate(func):
        @wraps(func)
        def wrapper(self, *args, **kwargs):
            sources = source if isinstance(source, (set, frozenset)) else {source}
            if self.state not in sources:
                allowed = " or ".join(sorted(s.value for s in sources))
                raise RuntimeError(f"{func.__name__}: state is {self.state.value}, not {allowed}")
            result = func(self, *args, **kwargs)
            old, self.state = self.state, target
            self._tell(old, target)
            return result
        wrapper.edges = (source, target)
        return wrapper
    return decorate


class Match:
    def __init__(self, rounds_to_win=2):
        self.state = State.WAITING
        self.score = {"T": 0, "CT": 0}
        self.to_win = rounds_to_win
        self.listeners = []
        self.history = []

    def on_change(self, func):
        self.listeners.append(func)
        return func

    def _tell(self, old, new):
        self.history.append((old, new))
        for listener in self.listeners:
            listener(old, new)

    @transition({State.WAITING, State.OVER}, State.FREEZE)
    def prepare(self):
        """Players get their money."""

    @transition(State.FREEZE, State.LIVE)
    def start(self, seconds):
        self.time = seconds

    @transition(State.LIVE, State.OVER)
    def finish(self, winner):
        self.score[winner] += 1
        return self.score[winner] >= self.to_win


match_ = Match()
count = 0


@match_.on_change
def count_changes(old, new):
    global count
    count += 1


match_.on_change(lambda old, new: print(f"  {old.value} -> {new.value}"))
for number, winner in enumerate(["T", "CT", "T", "T"], start=1):
    print(f"round {number}")
    match_.prepare()
    match_.start(seconds=90)
    if match_.finish(winner):
        print(f"{winner} win {match_.score['T']}:{match_.score['CT']}")
        break
print(count, len(match_.history), match_.prepare.__name__, match_.prepare.__doc__)
for bad in (lambda: match_.start(5), lambda: match_.finish("T")):
    try:
        bad()
    except RuntimeError as e:
        print("refused:", e)
print(Match.start.edges, State("live") is State.LIVE)
