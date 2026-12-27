from abc import ABC, abstractmethod
class Shape(ABC):
    @abstractmethod
    def area(self): ...
    @property
    @abstractmethod
    def name(self): ...
    def tell(self): return f"{self.name}: {self.area():.2f}"
class Sq(Shape):
    def __init__(self, a): self.a = a
    def area(self): return self.a ** 2
    name = property(lambda self: "square")
class Half(Shape):
    def area(self): return 0
print(Sq(3).tell(), isinstance(Sq(1), Shape), issubclass(Half, Shape), sorted(Half.__abstractmethods__))
for c in (Shape, Half):
    try: c()
    except TypeError as e: print(e)
class Free(ABC): pass
print(type(Free()).__name__)
from collections.abc import Iterable, Mapping, Callable, Sequence, Hashable
print(isinstance([], Iterable), isinstance(5, Iterable), isinstance({}, Mapping), callable(len), isinstance(len, Callable), isinstance((), Sequence), isinstance([], Hashable), isinstance("a", Hashable))
