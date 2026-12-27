"""The module `dataclasses`."""

from _native import define as _define
from copy import deepcopy as _deepcopy

__all__ = ["dataclass", "field", "Field", "FrozenInstanceError", "InitVar", "KW_ONLY", "MISSING",
           "fields", "asdict", "astuple", "make_dataclass", "replace", "is_dataclass"]


class FrozenInstanceError(AttributeError):
    pass


class _Mark:
    def __init__(self, text):
        self._text = text

    def __repr__(self):
        return self._text


MISSING = _Mark("<dataclasses._MISSING_TYPE object>")
KW_ONLY = _Mark("<dataclasses._KW_ONLY_TYPE object>")
_FACTORY = _Mark("<factory>")


class InitVar:
    def __init__(self, type):
        self.type = type

    def __class_getitem__(cls, type):
        return InitVar(type)

    def __repr__(self):
        return f"dataclasses.InitVar[{getattr(self.type, '__name__', self.type)}]"


class Field:
    __slots__ = ("name", "type", "default", "default_factory", "repr", "hash", "init", "compare",
                 "metadata", "kw_only", "_kind")

    def __init__(self, default, default_factory, init, repr, hash, compare, metadata, kw_only):
        self.name = None
        self.type = None
        self.default = default
        self.default_factory = default_factory
        self.init = init
        self.repr = repr
        self.hash = hash
        self.compare = compare
        self.metadata = {} if metadata is None else metadata
        self.kw_only = kw_only
        self._kind = "field"

    def __repr__(self):
        names = ("name", "type", "default", "default_factory", "init", "repr", "hash", "compare",
                 "metadata", "kw_only")
        return f"Field({','.join(f'{name}={getattr(self, name)!r}' for name in names)})"


def field(*, default=MISSING, default_factory=MISSING, init=True, repr=True, hash=None,
          compare=True, metadata=None, kw_only=MISSING):
    if default is not MISSING and default_factory is not MISSING:
        raise ValueError("cannot specify both default and default_factory")
    return Field(default, default_factory, init, repr, hash, compare, metadata, kw_only)


def _own_fields(cls, kw_only):
    found = []
    given = cls.__dict__
    for name, type in given.get("__annotations__", {}).items():
        text = type if isinstance(type, str) else repr(type)
        text = text.strip("'\"")
        short = text.split("[")[0].rsplit(".", 1)[-1]
        if short == "KW_ONLY" or type is KW_ONLY:
            kw_only = True
            continue
        default = given.get(name, MISSING)
        one = default if isinstance(default, Field) else field(default=default)
        one.name, one.type = name, type
        if short == "ClassVar":
            one._kind = "class"
        elif short == "InitVar" or isinstance(type, InitVar):
            one._kind = "init"
        if one._kind != "field" and one.default_factory is not MISSING:
            raise TypeError(f"field {name} cannot have a default factory")
        if one.kw_only is MISSING:
            one.kw_only = kw_only
        if one._kind == "field" and one.default is not MISSING and \
                getattr(one.default.__class__, "__hash__", 0) is None:
            raise ValueError(f"mutable default {one.default.__class__} for field {name} is not "
                             "allowed: use default_factory")
        found.append(one)
        if isinstance(default, Field):
            if one.default is MISSING:
                delattr(cls, name)
            else:
                setattr(cls, name, one.default)
    for name, value in list(given.items()):
        if isinstance(value, Field) and name not in given.get("__annotations__", {}):
            raise TypeError(f"{name!r} is a field but has no type annotation")
    return found


def _function(cls, name, args, body, values):
    lines = "".join(f"\n  {line}" for line in body or ["pass"])
    made = _define(f"def __make__({', '.join(values)}):\n def {name}({', '.join(args)}):{lines}\n"
                   f" return {name}\n", "__make__", values)
    made.__qualname__ = f"{cls.__qualname__}.{name}"
    made.__module__ = cls.__module__
    return made


def _init(cls, all_fields, frozen):
    plain = [f for f in all_fields if f.init and not f.kw_only]
    named = [f for f in all_fields if f.init and f.kw_only]
    before = None
    for f in plain:
        if f.default is MISSING and f.default_factory is MISSING:
            if before is not None:
                raise TypeError(f"non-default argument {f.name!r} follows default argument {before!r}")
        else:
            before = f.name
    values = {"_FACTORY": _FACTORY, "_set": object.__setattr__}
    me = "self" if all(f.name != "self" for f in all_fields) else "_dc_self"
    args = [me]
    body = []

    def arg(f):
        if f.default is not MISSING:
            values[f"_d_{f.name}"] = f.default
            return f"{f.name}=_d_{f.name}"
        return f"{f.name}=_FACTORY" if f.default_factory is not MISSING else f.name

    args += [arg(f) for f in plain]
    if named:
        args += ["*", *[arg(f) for f in named]]
    for f in all_fields:
        value = f.name
        if f.default_factory is not MISSING:
            values[f"_f_{f.name}"] = f.default_factory
            value = f"_f_{f.name}()"
            if f.init:
                value = f"{value} if {f.name} is _FACTORY else {f.name}"
        elif not f.init:
            # The class has it already.
            continue
        if f._kind == "init":
            continue
        body.append(f"_set({me}, {f.name!r}, {value})" if frozen else f"{me}.{f.name} = {value}")
    if hasattr(cls, "__post_init__"):
        extra = ", ".join(f.name for f in all_fields if f._kind == "init")
        body.append(f"{me}.__post_init__({extra})")
    return _function(cls, "__init__", args, body, values)


_showing = []


def _repr(cls, shown):
    def __repr__(self):
        if any(one is self for one in _showing):
            return "..."
        _showing.append(self)
        try:
            parts = [f"{name}={getattr(self, name)!r}" for name in shown]
        finally:
            _showing.pop()
        return f"{self.__class__.__qualname__}({', '.join(parts)})"

    __repr__.__qualname__ = f"{cls.__qualname__}.__repr__"
    return __repr__


def _row(who, names):
    return f"({''.join(f'{who}.{name}, ' for name in names)})"


def dataclass(cls=None, /, *, init=True, repr=True, eq=True, order=False, unsafe_hash=False,
              frozen=False, match_args=True, kw_only=False, slots=False, weakref_slot=False):
    def wrap(cls):
        return _process(cls, init, repr, eq, order, unsafe_hash, frozen, match_args, kw_only, slots)

    if cls is None:
        return wrap
    if not isinstance(cls, type):
        raise TypeError("dataclass() should be used as a class decorator")
    return wrap(cls)


class _Params:
    def __init__(self, frozen, order, eq):
        self.frozen, self.order, self.eq = frozen, order, eq


def _process(cls, init, repr, eq, order, unsafe_hash, frozen, match_args, kw_only, slots):
    known = {}
    from_frozen = from_open = False
    for base in reversed(cls.__mro__[1:]):
        inherited = base.__dict__.get("__dataclass_fields__")
        if inherited is None:
            continue
        known.update(inherited)
        if base.__dict__["__dataclass_params__"].frozen:
            from_frozen = True
        else:
            from_open = True
    own = _own_fields(cls, kw_only)
    for f in own:
        known[f.name] = f
    if from_frozen and not frozen:
        raise TypeError("cannot inherit non-frozen dataclass from a frozen one")
    if from_open and frozen:
        raise TypeError("cannot inherit frozen dataclass from a non-frozen one")
    if order and not eq:
        raise ValueError("eq must be true if order is true")
    given = dict(cls.__dict__)
    cls.__dataclass_fields__ = known
    cls.__dataclass_params__ = _Params(frozen, order, eq)
    in_init = [f for f in known.values() if f._kind != "class"]
    real = [f for f in known.values() if f._kind == "field"]
    if init:
        cls.__init__ = _init(cls, in_init, frozen)
    if repr and "__repr__" not in given:
        cls.__repr__ = _repr(cls, [f.name for f in real if f.repr])
    compared = [f.name for f in real if f.compare]
    if eq and "__eq__" not in given:
        same = " and ".join(f"self.{name} == other.{name}" for name in compared) or "True"
        cls.__eq__ = _function(cls, "__eq__", ["self", "other"], [
            "if self is other:", " return True", "if other.__class__ is self.__class__:",
            f" return {same}", "return NotImplemented"], {})
    if order:
        for name, sign in (("__lt__", "<"), ("__le__", "<="), ("__gt__", ">"), ("__ge__", ">=")):
            if name in given:
                raise TypeError(f"Cannot overwrite attribute {name} in class {cls.__name__}. "
                                "Consider using functools.total_ordering")
            setattr(cls, name, _function(cls, name, ["self", "other"], [
                "if other.__class__ is self.__class__:",
                f" return {_row('self', compared)} {sign} {_row('other', compared)}",
                "return NotImplemented"], {}))
    if frozen:
        names = {f.name for f in real}

        def __setattr__(self, name, value):
            if type(self) is cls or name in names:
                raise FrozenInstanceError(f"cannot assign to field {name!r}")
            super(cls, self).__setattr__(name, value)

        def __delattr__(self, name):
            if type(self) is cls or name in names:
                raise FrozenInstanceError(f"cannot delete field {name!r}")
            super(cls, self).__delattr__(name)

        for func in (__setattr__, __delattr__):
            if func.__name__ in given:
                raise TypeError(f"Cannot overwrite attribute {func.__name__} in class {cls.__name__}")
            setattr(cls, func.__name__, func)
    own_hash = given.get("__hash__", MISSING)
    has_hash = not (own_hash is MISSING or own_hash is None and "__eq__" in given)
    if unsafe_hash and has_hash:
        raise TypeError(f"Cannot overwrite attribute __hash__ in class {cls.__name__}")
    if unsafe_hash or eq and frozen and not has_hash:
        names = [f.name for f in real if (f.compare if f.hash is None else f.hash)]
        cls.__hash__ = _function(cls, "__hash__", ["self"], [f"return hash({_row('self', names)})"], {})
    elif eq and not has_hash:
        cls.__hash__ = None
    if match_args and "__match_args__" not in given:
        cls.__match_args__ = tuple([f.name for f in in_init if f.init and not f.kw_only])
    if slots:
        if "__slots__" in given:
            raise TypeError(f"{cls.__name__} already specifies __slots__")
        taken = [name for base in cls.__mro__[1:] for name in base.__dict__.get("__slots__", ())]
        names = [f.name for f in real if f.name not in taken]
        for name in names:
            if name in cls.__dict__:
                delattr(cls, name)
        cls.__slots__ = tuple(names)
    if cls.__doc__ is None:
        parts = []
        for f in in_init:
            if f.init:
                text = f.type if isinstance(f.type, str) else getattr(f.type, "__name__", str(f.type))
                parts.append(f"{f.name}: {text}")
                if f.default is not MISSING:
                    parts[-1] += f" = {f.default!r}"
                elif f.default_factory is not MISSING:
                    parts[-1] += " = <factory>"
        cls.__doc__ = f"{cls.__name__}({', '.join(parts)})"
    if "__replace__" not in given:
        cls.__replace__ = _replace
    return cls


def fields(class_or_instance):
    try:
        known = class_or_instance.__dataclass_fields__
    except AttributeError:
        raise TypeError("must be called with a dataclass type or instance") from None
    return tuple([f for f in known.values() if f._kind == "field"])


def is_dataclass(obj):
    return hasattr(obj if isinstance(obj, type) else type(obj), "__dataclass_fields__")


def _inside(value, turn):
    if hasattr(type(value), "__dataclass_fields__"):
        return turn(value)
    if isinstance(value, tuple) and hasattr(value, "_fields"):
        return type(value)(*[_inside(one, turn) for one in value])
    if isinstance(value, (list, tuple)):
        return type(value)([_inside(one, turn) for one in value])
    if isinstance(value, dict):
        items = {_inside(k, turn): _inside(v, turn) for k, v in value.items()}
        if hasattr(type(value), "default_factory") or hasattr(value, "default_factory"):
            return type(value)(value.default_factory, items)
        return items if type(value) is dict else type(value)(items)
    return _deepcopy(value)


def asdict(obj, *, dict_factory=dict):
    if isinstance(obj, type) or not is_dataclass(obj):
        raise TypeError("asdict() should be called on dataclass instances")

    def turn(obj):
        return dict_factory([(f.name, _inside(getattr(obj, f.name), turn)) for f in fields(obj)])

    return turn(obj)


def astuple(obj, *, tuple_factory=tuple):
    if isinstance(obj, type) or not is_dataclass(obj):
        raise TypeError("astuple() should be called on dataclass instances")

    def turn(obj):
        return tuple_factory([_inside(getattr(obj, f.name), turn) for f in fields(obj)])

    return turn(obj)


def _replace(self, /, **changes):
    for f in self.__dataclass_fields__.values():
        if f._kind == "class":
            continue
        if not f.init:
            if f.name in changes:
                raise TypeError(f"field {f.name} is declared with init=False, it cannot be "
                                "specified with replace()")
        elif f.name not in changes:
            if f._kind == "init" and f.default is MISSING:
                raise TypeError(f"InitVar {f.name!r} must be specified with replace()")
            changes[f.name] = getattr(self, f.name)
    return type(self)(**changes)


def replace(obj, /, **changes):
    if isinstance(obj, type) or not is_dataclass(obj):
        raise TypeError("replace() should be called on dataclass instances")
    return _replace(obj, **changes)


def make_dataclass(cls_name, fields, *, bases=(), namespace=None, **options):
    space = dict(namespace or {})
    types = {}
    for one in fields:
        if isinstance(one, str):
            name, type_ = one, "typing.Any"
        elif len(one) == 2:
            name, type_ = one
        else:
            name, type_, space[one[0]] = one
        if not name.isidentifier():
            raise TypeError(f"Field names must be valid identifiers: {name!r}")
        if name in types:
            raise TypeError(f"Field name duplicated: {name!r}")
        types[name] = type_
    space["__annotations__"] = types
    return dataclass(type(cls_name, tuple(bases), space), **options)
