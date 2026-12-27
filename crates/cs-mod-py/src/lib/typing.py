"""The module `typing`: names for people and editors, without any work while a plugin runs."""

import collections as _collections
import collections.abc as _abc
from abc import ABCMeta as _ABCMeta, abstractmethod
from _native import alias as _alias, type_text as _type_text

TYPE_CHECKING = False


def _text(item):
    if item is None or item is type(None):
        return "None"
    if isinstance(item, str):
        return f"ForwardRef({item!r})"
    return _type_text(item)


def _many(items):
    return items if isinstance(items, tuple) else (items,)


class _Name:
    """`Any`, `List`, ...: what is in `[]` is only kept."""

    def __init__(self, name, origin=None):
        self._name = name
        self.__origin__ = origin

    def __repr__(self):
        return f"typing.{self._name}"

    def __getitem__(self, items):
        items = _many(items)
        origin = self if self.__origin__ is None else self.__origin__
        return _alias(f"typing.{self._name}[{', '.join(map(_text, items))}]", origin, items)

    def __call__(self, *args, **kwargs):
        if self.__origin__ is None:
            raise TypeError(f"Cannot instantiate {self!r}")
        return self.__origin__(*args, **kwargs)

    def __mro_entries__(self, bases):
        return () if self.__origin__ is None else (self.__origin__,)

    def __or__(self, other):
        return Union[self, other]

    def __ror__(self, other):
        return Union[other, self]

    def __instancecheck__(self, obj):
        if self.__origin__ is None:
            raise TypeError(f"{self!r} cannot be used with isinstance()")
        return isinstance(obj, self.__origin__)

    def __hash__(self):
        return hash(self._name)


class _Union(_Name):
    def __getitem__(self, items):
        found = []
        for item in _many(items):
            if item is None:
                item = type(None)
            for one in getattr(item, "__args__", ()) if type(item).__name__ == "Union" else (item,):
                if one not in found:
                    found.append(one)
        if not found:
            raise TypeError("Cannot take a Union of no types.")
        if len(found) == 1:
            return found[0]
        return _alias(" | ".join(map(_text, found)), self, tuple(found), True)


class _Optional(_Name):
    def __getitem__(self, item):
        if isinstance(item, tuple):
            raise TypeError("typing.Optional requires a single type.")
        return Union[item, None]


class _Literal(_Name):
    def __getitem__(self, items):
        items = _many(items)
        return _alias(f"typing.Literal[{', '.join(map(repr, items))}]", self, items)


class _Callable(_Name):
    def __getitem__(self, items):
        if not isinstance(items, tuple) or len(items) != 2:
            raise TypeError("Callable must be used as Callable[[arg, ...], result].")
        args, result = items
        if isinstance(args, (list, tuple)):
            shown, args = f"[{', '.join(map(_text, args))}]", tuple(args)
        else:
            shown, args = _text(args), (args,)
        return _alias(f"typing.Callable[{shown}, {_text(result)}]", _abc.Callable, (*args, result))


class _Annotated(_Name):
    def __getitem__(self, items):
        if not isinstance(items, tuple) or len(items) < 2:
            raise TypeError("Annotated[...] should be used with at least two arguments (a type and "
                            "an annotation).")
        shown = ", ".join([_text(items[0]), *map(repr, items[1:])])
        return _alias(f"typing.Annotated[{shown}]", items[0], items[:1])


Any = _Name("Any")
Union = _Union("Union")
Optional = _Optional("Optional")
Literal = _Literal("Literal")
Callable = _Callable("Callable", _abc.Callable)
Annotated = _Annotated("Annotated")
NoReturn, Never, Self, LiteralString = map(_Name, ("NoReturn", "Never", "Self", "LiteralString"))
Final, ClassVar, TypeAlias, TypeGuard, TypeIs, Concatenate, Unpack, Required, NotRequired, ReadOnly = \
    map(_Name, ("Final", "ClassVar", "TypeAlias", "TypeGuard", "TypeIs", "Concatenate", "Unpack",
                "Required", "NotRequired", "ReadOnly"))
List, Dict, Set, FrozenSet, Tuple, Type = [
    _Name(name, origin) for name, origin in (("List", list), ("Dict", dict), ("Set", set),
                                             ("FrozenSet", frozenset), ("Tuple", tuple),
                                             ("Type", type))]
DefaultDict = _Name("DefaultDict", _collections.defaultdict)
OrderedDict = _Name("OrderedDict", _collections.OrderedDict)
Counter = _Name("Counter", _collections.Counter)
ChainMap = _Name("ChainMap", _collections.ChainMap)
Deque = _Name("Deque", _collections.deque)
Hashable, Iterable, Iterator, Reversible, Sized, Container, Collection, Generator = [
    _Name(name, getattr(_abc, name)) for name in ("Hashable", "Iterable", "Iterator", "Reversible",
                                                  "Sized", "Container", "Collection", "Generator")]
Sequence, MutableSequence, Mapping, MutableMapping, MutableSet, KeysView, ItemsView, ValuesView = [
    _Name(name, getattr(_abc, name)) for name in ("Sequence", "MutableSequence", "Mapping",
                                                  "MutableMapping", "MutableSet", "KeysView",
                                                  "ItemsView", "ValuesView")]
AbstractSet = _Name("AbstractSet", _abc.Set)
Awaitable, Coroutine, AsyncIterable, AsyncIterator = [
    _Name(name, getattr(_abc, name)) for name in ("Awaitable", "Coroutine", "AsyncIterable",
                                                  "AsyncIterator")]
Text = str
Match = _Name("Match")
Pattern = _Name("Pattern")


class TypeVar:
    def __init__(self, name, *constraints, bound=None, covariant=False, contravariant=False,
                 infer_variance=False, default=None):
        self.__name__ = name
        self.__constraints__ = constraints
        self.__bound__ = bound
        self._sign = "+" if covariant else "-" if contravariant else "~"

    def __repr__(self):
        return self._sign + self.__name__

    def __or__(self, other):
        return Union[self, other]

    def __ror__(self, other):
        return Union[other, self]


class ParamSpec(TypeVar):
    args = property(lambda self: self)
    kwargs = property(lambda self: self)


class TypeVarTuple(TypeVar):
    def __repr__(self):
        return self.__name__

    def __iter__(self):
        yield self


AnyStr = TypeVar("AnyStr", bytes, str)


class Generic:
    __slots__ = ()

    def __class_getitem__(cls, items):
        items = _many(items)
        name = "typing.Generic" if cls is Generic else _type_text(cls)
        return _alias(f"{name}[{', '.join(map(_text, items))}]", cls, items)


class _ProtocolMeta(_ABCMeta):
    def __instancecheck__(cls, instance):
        if cls.__dict__.get("_is_protocol") and cls is not Protocol:
            if not cls.__dict__.get("_is_runtime"):
                raise TypeError("Instance and class checks can only be used with @runtime_checkable "
                                "protocols")
            return all(hasattr(instance, name) for name in cls._wanted())
        return _ABCMeta.__instancecheck__(cls, instance)

    def __subclasscheck__(cls, subclass):
        if cls.__dict__.get("_is_protocol") and cls is not Protocol and cls not in subclass.__mro__:
            if not cls.__dict__.get("_is_runtime"):
                raise TypeError("Instance and class checks can only be used with @runtime_checkable "
                                "protocols")
            return all(hasattr(subclass, name) for name in cls._wanted())
        return _ABCMeta.__subclasscheck__(cls, subclass)

    def _wanted(cls):
        names = []
        for one in cls.__mro__:
            if one.__dict__.get("_is_protocol") and one is not Protocol:
                names += [name for name in (*one.__dict__, *one.__dict__.get("__annotations__", ()))
                          if name not in _NO_MEMBERS]
        return names


_NO_MEMBERS = {"__module__", "__qualname__", "__doc__", "__annotations__", "__slots__", "__dict__",
               "_is_protocol", "_is_runtime", "__class_getitem__", "__init__", "__hash__"}


class Protocol(Generic, metaclass=_ProtocolMeta):
    __slots__ = ()
    _is_protocol = True

    def __init_subclass__(cls, *args, **kwargs):
        super().__init_subclass__(*args, **kwargs)
        if "_is_protocol" not in cls.__dict__:
            cls._is_protocol = Protocol in cls.__bases__

    def __new__(cls, *args, **kwargs):
        if cls.__dict__.get("_is_protocol"):
            raise TypeError("Protocols cannot be instantiated")
        return object.__new__(cls)


def runtime_checkable(cls):
    if not cls.__dict__.get("_is_protocol"):
        raise TypeError("@runtime_checkable can be only applied to protocol classes, got "
                        f"{cls!r}")
    cls._is_runtime = True
    return cls


class _Supports(Protocol):
    pass


SupportsInt = SupportsFloat = SupportsIndex = SupportsAbs = SupportsRound = SupportsBytes = _Supports


class _NamedTupleMeta(type):
    def __new__(metacls, typename, bases, space):
        if space.get("_root"):
            return type.__new__(metacls, typename, bases, space)
        names = list(space.get("__annotations__", {}))
        defaults = []
        for name in names:
            if name in space:
                defaults.append(space[name])
            elif defaults:
                with_default = [one for one in names if one in space]
                late = "s" if len(with_default) > 1 else ""
                raise TypeError(f"Non-default namedtuple field {name} cannot follow default "
                                f"field{late} {', '.join(with_default[:len(defaults)])}")
        made = _collections.namedtuple(typename, names, defaults=defaults,
                                       module=space.get("__module__"))
        made.__annotations__ = dict(space.get("__annotations__", {}))
        for name, value in space.items():
            if name in ("__new__", "__init__", "__slots__", "__getnewargs__", "_fields",
                        "_field_defaults", "_make", "_replace", "_asdict"):
                raise AttributeError(f"Cannot overwrite NamedTuple attribute {name}")
            if name not in ("__annotations__", "__module__", "__classcell__") and name not in names:
                setattr(made, name, value)
        return made


class _NamedTupleBase(metaclass=_NamedTupleMeta):
    _root = True


class _NamedTuple:
    def __call__(self, typename, fields=(), /, **kwargs):
        fields = [*fields, *kwargs.items()]
        made = _collections.namedtuple(typename, [name for name, _ in fields])
        made.__annotations__ = dict(fields)
        return made

    def __mro_entries__(self, bases):
        return (_NamedTupleBase,)

    def __repr__(self):
        return "<function NamedTuple>"


NamedTuple = _NamedTuple()


class _TypedDictMeta(type):
    def __new__(metacls, name, bases, space, total=True):
        if space.get("_root"):
            return type.__new__(metacls, name, bases, space)
        types = {}
        required = set()
        optional = set()
        for base in bases:
            types.update(base.__dict__.get("__annotations__", {}))
            required |= base.__dict__.get("__required_keys__", frozenset())
            optional |= base.__dict__.get("__optional_keys__", frozenset())
        for key, value in space.get("__annotations__", {}).items():
            types[key] = value
            text = value if isinstance(value, str) else repr(value)
            is_optional = "NotRequired[" in text or not total and "Required[" not in text
            (optional if is_optional else required).add(key)
        return type.__new__(metacls, name, (_TypedDictBase,), {
            "__module__": space.get("__module__", "__main__"), "__annotations__": types,
            "__qualname__": space.get("__qualname__", name), "__doc__": space.get("__doc__"),
            "__required_keys__": frozenset(required), "__optional_keys__": frozenset(optional),
            "__total__": total})

    def __call__(cls, *args, **kwargs):
        return dict(*args, **kwargs)

    def __instancecheck__(cls, instance):
        raise TypeError("TypedDict does not support instance and class checks")


class _TypedDictBase(metaclass=_TypedDictMeta):
    _root = True


class _TypedDict:
    def __call__(self, typename, fields, /, *, total=True):
        return _TypedDictMeta(typename, (_TypedDictBase,), {"__annotations__": dict(fields)},
                              total=total)

    def __mro_entries__(self, bases):
        return (_TypedDictBase,)

    def __repr__(self):
        return "<function TypedDict>"


TypedDict = _TypedDict()


class NewType:
    def __init__(self, name, tp):
        self.__name__ = self.__qualname__ = name
        self.__supertype__ = tp

    def __call__(self, x, /):
        return x

    def __repr__(self):
        return f"__main__.{self.__name__}"

    def __or__(self, other):
        return Union[self, other]

    def __ror__(self, other):
        return Union[other, self]


def cast(typ, val):
    return val


def assert_type(val, typ, /):
    return val


def reveal_type(obj, /):
    print(f"Runtime type is {type(obj).__name__!r}")
    return obj


def assert_never(arg, /):
    raise AssertionError(f"Expected code to be unreachable, but got: {arg!r}")


def overload(func):
    def overloaded(*args, **kwds):
        raise NotImplementedError("You should not call an overloaded function. A series of "
                                  "@overload-decorated functions outside a stub module should "
                                  "always be followed by an implementation that is not "
                                  "@overload-ed.")

    return overloaded


def final(f):
    f.__final__ = True
    return f


def override(method, /):
    method.__override__ = True
    return method


def no_type_check(arg):
    return arg


def dataclass_transform(**kwargs):
    return lambda cls: cls


def get_type_hints(obj, globalns=None, localns=None, include_extras=False):
    found = {}
    if isinstance(obj, type):
        for one in reversed(obj.__mro__):
            found.update(one.__dict__.get("__annotations__", {}))
    else:
        found.update(getattr(obj, "__annotations__", {}))
    return found


def get_origin(tp):
    return getattr(tp, "__origin__", None)


def get_args(tp):
    return getattr(tp, "__args__", ())
