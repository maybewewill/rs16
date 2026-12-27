from __future__ import annotations
from typing import Any, Optional, Union, List, Dict, Tuple, Callable, Iterable, NamedTuple, TypedDict, Protocol, Generic, TypeVar, Literal, Final, ClassVar, cast, TYPE_CHECKING
T = TypeVar("T"); MAX: Final = 5; Names = List[str]
class P(NamedTuple): x: int; y: int = 0
class D(TypedDict, total=False): name: str; n: int
class Box(Generic[T]):
    kind: ClassVar[str] = "box"
    def __init__(self, v: T) -> None: self.v: T = v
    def get(self) -> Optional[T]: return self.v
class Has(Protocol):
    def go(self) -> int: ...
def f(a: int | None, b: Union[int, str] = 1, *c: Any, cb: Callable[[int], str] = str, **k: Dict[str, Tuple[int, ...]]) -> Iterable[Missing]: return [cb(a), b, c, k]
print(P(1), P(1, 2).y, P(3)._asdict(), D(name="a"), Box[int](5).get(), Box("x").kind, f(1), cast(int, "a"), TYPE_CHECKING, MAX, T, isinstance(Box(1), Box)); x: Later = 5; y: int; print(x)
