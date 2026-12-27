"""An event bus with priorities, wildcards, one-time handlers and errors that do not stop it."""
from collections import defaultdict
from functools import partial


class Event(dict):
    def __getattr__(self, name):
        try:
            return self[name]
        except KeyError:
            raise AttributeError(f"event {self['name']!r} has no {name!r}") from None


class Bus:
    def __init__(self):
        self._handlers = defaultdict(list)
        self.errors = []

    def on(self, name, func=None, *, priority=0, once=False):
        if func is None:
            return partial(self.on, name, priority=priority, once=once)
        entry = (-priority, len(self._handlers[name]), func, once)
        self._handlers[name].append(entry)
        self._handlers[name].sort(key=lambda e: e[:2])
        return func

    def emit(self, name, /, **data):
        event = Event(data, name=name, stopped=False)
        prefix, _, _ = name.partition(".")
        for key in (name, f"{prefix}.*", "*"):
            for entry in self._handlers[key][:]:
                if event.stopped:
                    return event
                *_, func, once = entry
                if once:
                    self._handlers[key].remove(entry)
                try:
                    if func(event) is False:
                        event["stopped"] = True
                except Exception as e:
                    self.errors.append((name, func.__name__, e))
        return event


bus = Bus()
seen = []


@bus.on("player.hurt", priority=10)
def armour(e):
    e["damage"] = max(0, e.damage - e.get("armour", 0))


@bus.on("player.hurt")
def hurt(e):
    seen.append(f"{e.who} -{e.damage}")
    if e.damage > 90:
        return False


@bus.on("player.*", once=True)
def first(e):
    seen.append(f"first: {e.name}")


@bus.on("*")
def everything(e):
    seen.append(f"any {e.name} {sorted(k for k in e if k not in ('name', 'stopped'))}")
    e.nothing_here


class Stats:
    def __init__(self, bus):
        self.total = 0
        bus.on("player.hurt", self.add, priority=-1)

    def add(self, e):
        self.total += e.damage


stats = Stats(bus)
bus.emit("player.hurt", who="Ann", damage=30, armour=10)
bus.emit("player.jump", who="Bob")
bus.emit("player.hurt", who="Cy", damage=99)
result = bus.emit("round.end")
print(*seen, sep="\n")
print(stats.total, result, result.stopped, len(bus.errors))
for name, func, error in bus.errors:
    print(f"{name}: {func}: {type(error).__name__}: {error}")
print({k: len(v) for k, v in bus._handlers.items() if v})
