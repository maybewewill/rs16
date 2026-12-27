"""The module `collections.abc`: `isinstance` asks which methods a class has."""

from _native import has as _has, kind as _kind
from abc import ABCMeta as _ABCMeta, abstractmethod as _abstract


class _Asks(_ABCMeta):
    def __subclasscheck__(cls, subclass):
        asks = cls.__dict__.get("_asks")
        if asks and _has(subclass, asks):
            return True
        return _ABCMeta.__subclasscheck__(cls, subclass)


class Hashable(metaclass=_Asks):
    _asks = ("__hash__",)

    @_abstract
    def __hash__(self):
        return 0


class Iterable(metaclass=_Asks):
    _asks = ("__iter__",)

    @_abstract
    def __iter__(self):
        while False:
            yield None


class Iterator(Iterable):
    _asks = ("__iter__", "__next__")

    @_abstract
    def __next__(self):
        raise StopIteration

    def __iter__(self):
        return self


class Reversible(Iterable):
    _asks = ("__iter__", "__reversed__")


class Generator(Iterator):
    _asks = ("__iter__", "__next__", "send", "throw", "close")


class Sized(metaclass=_Asks):
    _asks = ("__len__",)

    @_abstract
    def __len__(self):
        return 0


class Container(metaclass=_Asks):
    _asks = ("__contains__",)

    @_abstract
    def __contains__(self, x):
        return False


class Collection(Sized, Iterable, Container):
    _asks = ("__len__", "__iter__", "__contains__")


class Callable(metaclass=_Asks):
    _asks = ("__call__",)

    @_abstract
    def __call__(self, *args, **kwds):
        return False


class Sequence(Reversible, Collection):
    _asks = None

    @_abstract
    def __getitem__(self, index):
        raise IndexError

    def __iter__(self):
        at = 0
        try:
            while True:
                yield self[at]
                at += 1
        except IndexError:
            return

    def __contains__(self, value):
        return any(one is value or one == value for one in self)

    def __reversed__(self):
        for at in reversed(range(len(self))):
            yield self[at]

    def index(self, value, start=0, stop=None):
        for at, one in enumerate(self):
            if at >= start and (stop is None or at < stop) and (one is value or one == value):
                return at
        raise ValueError

    def count(self, value):
        return sum(1 for one in self if one is value or one == value)


class MutableSequence(Sequence):
    @_abstract
    def __setitem__(self, index, value):
        raise IndexError

    @_abstract
    def __delitem__(self, index):
        raise IndexError

    @_abstract
    def insert(self, index, value):
        raise IndexError

    def append(self, value):
        self.insert(len(self), value)

    def clear(self):
        while len(self):
            self.pop()

    def reverse(self):
        n = len(self)
        for at in range(n // 2):
            self[at], self[n - at - 1] = self[n - at - 1], self[at]

    def extend(self, values):
        for value in list(values):
            self.append(value)

    def pop(self, index=-1):
        value = self[index]
        del self[index]
        return value

    def remove(self, value):
        del self[self.index(value)]

    def __iadd__(self, values):
        self.extend(values)
        return self


class Set(Collection):
    _asks = None

    @classmethod
    def _from_iterable(cls, it):
        return cls(it)

    def __le__(self, other):
        return len(self) <= len(other) and all(one in other for one in self)

    def __lt__(self, other):
        return len(self) < len(other) and self <= other

    def __ge__(self, other):
        return len(self) >= len(other) and all(one in self for one in other)

    def __gt__(self, other):
        return len(self) > len(other) and self >= other

    def __eq__(self, other):
        if not isinstance(other, Set):
            return NotImplemented
        return len(self) == len(other) and self <= other

    def __and__(self, other):
        return self._from_iterable(one for one in other if one in self)

    def __or__(self, other):
        return self._from_iterable(one for part in (self, other) for one in part)

    def __sub__(self, other):
        return self._from_iterable(one for one in self if one not in other)

    def __xor__(self, other):
        return (self - other) | self._from_iterable(one for one in other if one not in self)

    def isdisjoint(self, other):
        return not any(one in self for one in other)


class MutableSet(Set):
    @_abstract
    def add(self, value):
        raise NotImplementedError

    @_abstract
    def discard(self, value):
        raise NotImplementedError

    def remove(self, value):
        if value not in self:
            raise KeyError(value)
        self.discard(value)

    def pop(self):
        for value in self:
            break
        else:
            raise KeyError
        self.discard(value)
        return value

    def clear(self):
        while len(self):
            self.pop()


class Mapping(Collection):
    _asks = None

    @_abstract
    def __getitem__(self, key):
        raise KeyError

    def get(self, key, default=None):
        try:
            return self[key]
        except KeyError:
            return default

    def __contains__(self, key):
        try:
            self[key]
        except KeyError:
            return False
        return True

    def keys(self):
        return {key: None for key in self}.keys()

    def items(self):
        return {key: self[key] for key in self}.items()

    def values(self):
        return {key: self[key] for key in self}.values()

    def __eq__(self, other):
        if not isinstance(other, Mapping):
            return NotImplemented
        return dict(self.items()) == dict(other.items())

    __hash__ = None


class MutableMapping(Mapping):
    _none = object()

    @_abstract
    def __setitem__(self, key, value):
        raise KeyError

    @_abstract
    def __delitem__(self, key):
        raise KeyError

    def pop(self, key, default=_none):
        try:
            value = self[key]
        except KeyError:
            if default is MutableMapping._none:
                raise
            return default
        del self[key]
        return value

    def popitem(self):
        for key in self:
            break
        else:
            raise KeyError
        value = self[key]
        del self[key]
        return key, value

    def clear(self):
        while len(self):
            self.popitem()

    def update(self, other=(), /, **kwds):
        for key, value in dict(other, **kwds).items():
            self[key] = value

    def setdefault(self, key, default=None):
        if key not in self:
            self[key] = default
        return self[key]


class MappingView(Sized):
    pass


class KeysView(MappingView, Set):
    pass


class ItemsView(MappingView, Set):
    pass


class ValuesView(MappingView, Collection):
    pass


class Awaitable(metaclass=_Asks):
    _asks = ("__await__",)


class Coroutine(Awaitable):
    pass


class AsyncIterable(metaclass=_Asks):
    _asks = ("__aiter__",)


class AsyncIterator(AsyncIterable):
    _asks = ("__aiter__", "__anext__")


for _one in (list, _kind("deque")):
    MutableSequence.register(_one)
for _one in (tuple, str, range, bytes):
    Sequence.register(_one)
Set.register(frozenset)
MutableSet.register(set)
MutableMapping.register(dict)
KeysView.register(_kind("dict_keys"))
ItemsView.register(_kind("dict_items"))
ValuesView.register(_kind("dict_values"))
