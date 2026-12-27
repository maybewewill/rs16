from abc import ABC, abstractmethod
class Shape(ABC):
    @abstractmethod
    def area(self): ...
    @property
    @abstractmethod
    def name(self): ...
    def show(self): return f"{self.name}: {self.area()}"
class Sq(Shape):
    def __init__(self, s): self.s = s
    def area(self): return self.s ** 2
    @property
    def name(self): return "square"
print(Sq(3).show(), isinstance(Sq(1), Shape))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: Shape())
class Half(Shape):
    def area(self): return 1
t(lambda: Half())
print(sorted(Shape.__abstractmethods__), sorted(Half.__abstractmethods__), Sq.__abstractmethods__)
Shape.register(int); print(isinstance(5, Shape), issubclass(int, Shape), isinstance("a", Shape))
class NotAbc:
    @abstractmethod
    def f(self): ...
print(type(NotAbc()).__name__)
class Late(Shape):
    @abstractmethod
    def area(self): return super().area()
class Late2(Late):
    name = "x"
    def area(self): return super().area()
print(Late2().area())
