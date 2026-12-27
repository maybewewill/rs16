from __future__ import annotations
from typing import (Any, Optional, Union, List, Dict, Set, Tuple, Callable, Iterable, Iterator, Generator, TypeVar, Generic, NamedTuple, TypedDict, Protocol, Literal, Final, ClassVar, cast, overload, TYPE_CHECKING, Sequence, Mapping, runtime_checkable, NewType, Deque, DefaultDict, Annotated, Type, NoReturn)
if TYPE_CHECKING:
    from nowhere import Nothing
T = TypeVar("T")
class Stack(Generic[T]):
    def __init__(self) -> None: self.items: List[T] = []
    def push(self, x: T) -> None: self.items.append(x)
    def pop(self) -> T: return self.items.pop()
s: Stack[int] = Stack(); s.push(1); s.push(2); print(s.pop(), s.items, Stack[int]().items)
class Emp(NamedTuple):
    """An employee."""
    name: str
    id: int = 3
    def hi(self) -> str: return f"{self.name}:{self.id}"
e = Emp("A"); print(e, e.hi(), e.name, e == ("A", 3), Emp("B", 4)._asdict(), Emp._fields, isinstance(e, tuple), Emp.__doc__)
class TD(TypedDict, total=False):
    a: int
    b: str
d: TD = {"a": 1}; print(d, TD(a=1, b="x"), type(TD(a=1)).__name__)
@runtime_checkable
class Runs(Protocol):
    def run(self) -> None: ...
class R:
    def run(self): pass
print(isinstance(R(), Runs), isinstance(5, Runs))
def f(a: Optional[int] = None, *b: Union[int, str], c: Callable[[int], str] = str, **d: Any) -> Dict[str, List[Tuple[int, ...]]]: return {"a": [(1,)]}
print(f(), cast(int, "x"), List[int], Dict[str, int], Optional[int], Union[int, str], Tuple[int, ...], Callable[[int], str], Any, Literal["a", 1], Set[str], Iterable[int], T, Final, Union[int, None], Union[int, int], List)
UserId = NewType("UserId", int); print(UserId(5) + 1, UserId.__name__)
X: Final = 5; Vec = List[float]; Pair = Tuple[int, int]; print(X, Vec, Pair, list[int], dict[str, list[int]], tuple[int, ...], int | None, int | str, type[int], list[Any] if False else "")
@overload
def g(x: int) -> int: ...
@overload
def g(x: str) -> str: ...
def g(x): return x
print(g(1), g("a"))
def gen() -> Generator[int, None, str]: yield 1; return "x"
print(list(gen()))
class Repo(Generic[T]):
    def __init__(self, kind: Type[T]): self.kind = kind
    def make(self, *a) -> T: return self.kind(*a)
print(Repo(int).make("5"), Repo[str](str).make(5))
