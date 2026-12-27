from abc import ABC, abstractmethod
from typing import Optional, List
class Command(ABC):
    registry: dict = {}
    name: str = ""
    def __init_subclass__(cls, **kw):
        super().__init_subclass__(**kw)
        if cls.name: Command.registry[cls.name] = cls
    @abstractmethod
    def run(self, args: List[str]) -> str: """Run it."""
    @classmethod
    def dispatch(cls, line: str) -> Optional[str]:
        name, *args = line.split()
        found = cls.registry.get(name)
        return found().run(args) if found else None
class Slap(Command):
    name = "slap"
    def run(self, args): return f"slapped {', '.join(args) or 'nobody'}"
class Sum(Command):
    name = "sum"
    def run(self, args):
        try: return str(sum(int(a) for a in args))
        except ValueError as e: return f"error: {e}"
for l in ("slap al bo", "sum 1 2 3", "sum a", "nope", "slap"): print(Command.dispatch(l))
print(sorted(Command.registry), Slap.run.__name__, Command.run.__doc__)
