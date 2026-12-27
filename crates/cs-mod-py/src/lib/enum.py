"""The module `enum`."""

from types import MappingProxyType as _Proxy

__all__ = ["EnumType", "EnumMeta", "Enum", "IntEnum", "StrEnum", "Flag", "IntFlag", "ReprEnum",
           "auto", "unique", "property", "member", "nonmember", "FlagBoundary", "STRICT",
           "CONFORM", "EJECT", "KEEP"]

_MISSING = object()
Enum = Flag = ReprEnum = None


class member:
    def __init__(self, value):
        self.value = value


class nonmember:
    def __init__(self, value):
        self.value = value


class auto:
    """The next value; `A | B` of such values is worked out when the values are known."""

    def __init__(self, work=None):
        self.value = _MISSING
        self._work = work

    def _known(self):
        if self.value is _MISSING and self._work is not None:
            func, a, b = self._work
            a, b = [one._known() if isinstance(one, auto) else one for one in (a, b)]
            if a is not _MISSING and b is not _MISSING:
                self.value = func(a, b)
        return self.value

    def __or__(self, other):
        return auto((lambda a, b: a | b, self, other))

    def __ror__(self, other):
        return auto((lambda a, b: a | b, other, self))

    def __and__(self, other):
        return auto((lambda a, b: a & b, self, other))

    def __xor__(self, other):
        return auto((lambda a, b: a ^ b, self, other))

    def __invert__(self):
        return auto((lambda a, b: ~a, self, 0))

    def __repr__(self):
        return "auto()"


class FlagBoundary:
    pass


STRICT, CONFORM, EJECT, KEEP = "strict", "conform", "eject", "keep"


def _is_member_name(cls, name, value):
    if name[:1] == "_" and (name[:2] == "__" and name[-2:] == "__" or name[-1:] == "_"
                            or name.startswith(f"_{cls}__")):
        return False
    return not (isinstance(value, (nonmember, type)) or hasattr(type(value), "__get__")
                or hasattr(value, "__code__") or isinstance(value, (staticmethod, classmethod, property)))


class EnumType(type):
    def __new__(metacls, cls, bases, classdict, *, boundary=None, **kwds):
        if Enum is None:
            return type.__new__(metacls, cls, bases, classdict)
        member_type = object
        for base in bases:
            for one in base.__mro__:
                if isinstance(one, EnumType):
                    if one.__dict__.get("_member_names_"):
                        raise TypeError(f"<enum {cls!r}> cannot extend {one!r}")
                    if one._member_type_ is not object:
                        member_type = one._member_type_
                elif one is not object and member_type is object and (
                        "__new__" in one.__dict__ or one in (int, str, float, tuple, bytes)):
                    member_type = one
        ignore = classdict.pop("_ignore_", ())
        if isinstance(ignore, str):
            ignore = ignore.replace(",", " ").split()
        for name in ignore:
            classdict.pop(name, None)
        make = classdict.get("_generate_next_value_")
        if make is None:
            for base in bases:
                make = getattr(base, "_generate_next_value_", None) or make
                if make is not None:
                    break
        elif isinstance(make, (staticmethod, classmethod)):
            make = make.__func__
        values = {}
        space = {}
        last = []
        for name, value in classdict.items():
            if isinstance(value, member):
                value = value.value
            elif not _is_member_name(cls, name, value):
                if name in ("mro", ""):
                    raise ValueError(f"Invalid enum member name(s) {name!r}")
                space[name] = value.value if isinstance(value, nonmember) else value
                continue

            def known(value):
                if isinstance(value, auto):
                    if value._known() is _MISSING:
                        value.value = make(name, 1, len(last), last[:])
                    return value.value
                return value

            if isinstance(value, tuple) and any(isinstance(one, auto) for one in value):
                value = tuple([known(one) for one in value])
            else:
                value = known(value)
            values[name] = value
            last.append(value)
        if "_generate_next_value_" in space and not isinstance(space["_generate_next_value_"], staticmethod):
            space["_generate_next_value_"] = staticmethod(space["_generate_next_value_"])
        space["_member_names_"] = []
        space["_member_map_"] = {}
        space["_value2member_map_"] = {}
        space["_unhashable_values_"] = []
        space["_member_type_"] = member_type
        # `type.__new__` must not call `__init_subclass__` before the members are there, but no
        # one looks: it comes at once here.
        self = type.__new__(metacls, cls, bases, space, **kwds)
        is_flag = Flag is not None and issubclass(self, Flag)
        if is_flag:
            if boundary is not None:
                type.__setattr__(self, "_boundary_", boundary)
            type.__setattr__(self, "_flag_mask_", 0)
        for name in ("__repr__", "__str__", "__format__"):
            if name in space:
                continue
            if ReprEnum is not None and ReprEnum in bases and name != "__repr__":
                if member_type is object:
                    raise TypeError("ReprEnum subclasses must be mixed with a data type (i.e. int, "
                                    "str, float, etc.)")
                type.__setattr__(self, name, _plain_text if name == "__str__" else _plain_format)
                continue
            # The texts are those of the enum, not of the number or text that a member is.
            for one in self.__mro__:
                if name in one.__dict__:
                    if one is object or one in member_type.__mro__:
                        type.__setattr__(self, name, getattr(bases[-1], name))
                    break
        if is_flag:
            # The operators of the flag, not those of the number that a member is.
            for name in ("__or__", "__and__", "__xor__", "__ror__", "__rand__", "__rxor__", "__invert__"):
                if name not in space:
                    type.__setattr__(self, name, getattr(Flag, name))
        new = None
        for one in self.__mro__:
            if isinstance(one, EnumType) and one is not Enum and "__new__" in one.__dict__:
                new = one.__dict__["__new__"]
                new = getattr(new, "__func__", new)
                break
        init = self.__init__ is not object.__init__ and self.__init__ is not member_type.__init__
        for name, value in values.items():
            args = value if isinstance(value, tuple) and member_type is not tuple else (value,)
            if new is not None:
                one = new(self, *args)
                if not hasattr(one, "_value_"):
                    one._value_ = value if member_type is object else member_type(*args)
            elif member_type is object:
                one = object.__new__(self)
                one._value_ = value
            else:
                one = member_type.__new__(self, *args)
                if not hasattr(one, "_value_"):
                    one._value_ = member_type(*args)
            one._name_ = name
            if init:
                one.__init__(*args)
            self._add(name, one, is_flag)
        for name in values:
            self._member_map_[name]._sort_order_ = self._member_names_.index(name) \
                if name in self._member_names_ else len(self._member_names_)
        return self

    def _add(self, name, one, is_flag):
        value = one._value_
        try:
            found = self._value2member_map_.get(value)
        except TypeError:
            found = None
            for other in self._unhashable_values_:
                if other._value_ == value:
                    found = other
        if found is not None:
            one = found
        else:
            try:
                self._value2member_map_[value] = one
            except TypeError:
                self._unhashable_values_.append(one)
            if is_flag and isinstance(value, int):
                type.__setattr__(self, "_flag_mask_", self._flag_mask_ | value)
                single = value > 0 and value & (value - 1) == 0
            else:
                single = True
            if single:
                self._member_names_.append(name)
        self._member_map_[name] = one
        type.__setattr__(self, name, one)

    def __call__(cls, value=_MISSING, names=_MISSING, *more, module=None, qualname=None, type=None,
                 start=1, boundary=None):
        if names is _MISSING and not more:
            if value is _MISSING:
                raise TypeError("EnumType.__call__() missing 1 required positional argument: 'value'")
            return cls._find(value)
        if cls._member_map_:
            return cls._find((value, names, *more))
        if isinstance(names, str):
            names = names.replace(",", " ").split()
        space = {}
        if isinstance(names, dict):
            names = list(names.items())
        last = []
        for at, one in enumerate(names):
            if isinstance(one, str):
                space[one] = cls._generate_next_value_(one, start, at, last[:])
                last.append(space[one])
            else:
                space[one[0]] = one[1]
                last.append(one[1])
        if module is not None:
            space["__module__"] = module
        bases = (cls,) if type is None else (type, cls)
        return EnumType(value, bases, space, boundary=boundary)

    def _find(cls, value):
        if type(value) is cls:
            return value
        try:
            found = cls._value2member_map_.get(value)
        except TypeError:
            found = None
            for one in cls._unhashable_values_:
                if one._value_ == value:
                    found = one
        if found is not None:
            return found
        found = cls._missing_(value)
        if isinstance(found, cls):
            return found
        if found is None:
            raise ValueError(f"{value!r} is not a valid {cls.__qualname__}")
        raise TypeError(f"error in {cls.__name__}._missing_: returned {found!r} instead of None or "
                        "a valid member")

    def __getitem__(cls, name):
        return cls._member_map_[name]

    def __contains__(cls, value):
        if isinstance(value, cls):
            return True
        try:
            if value in cls._value2member_map_:
                return True
        except TypeError:
            return any(one._value_ == value for one in cls._unhashable_values_)
        if Flag is not None and issubclass(cls, Flag):
            try:
                cls._find(value)
                return True
            except ValueError:
                return False
        return False

    def __iter__(cls):
        return iter([cls._member_map_[name] for name in cls._member_names_])

    def __reversed__(cls):
        return iter([cls._member_map_[name] for name in reversed(cls._member_names_)])

    def __len__(cls):
        return len(cls._member_names_)

    def __bool__(cls):
        return True

    @property
    def __members__(cls):
        return _Proxy(cls._member_map_)

    def __repr__(cls):
        kind = "flag" if Flag is not None and issubclass(cls, Flag) else "enum"
        return f"<{kind} {cls.__name__!r}>"

    def __setattr__(cls, name, value):
        if name in cls.__dict__.get("_member_map_", ()):
            raise AttributeError(f"cannot reassign member {name!r}")
        type.__setattr__(cls, name, value)

    def __delattr__(cls, name):
        if name in cls.__dict__.get("_member_map_", ()):
            raise AttributeError(f"{cls.__name__!r} cannot delete member {name!r}.")
        type.__delattr__(cls, name)


EnumMeta = EnumType


def _plain_text(self):
    return self._member_type_.__repr__(self) if self._member_type_ is not str else str.__str__(self)


def _plain_format(self, spec):
    return self._member_type_.__format__(self, spec)


class Enum(metaclass=EnumType):
    _member_names_ = []
    _member_map_ = {}
    _member_type_ = object

    @property
    def name(self):
        return self._name_

    @name.setter
    def name(self, value):
        raise AttributeError("<enum 'Enum'> cannot set attribute 'name'")

    @property
    def value(self):
        return self._value_

    @value.setter
    def value(self, value):
        raise AttributeError("<enum 'Enum'> cannot set attribute 'value'")

    @staticmethod
    def _generate_next_value_(name, start, count, last_values):
        if not last_values:
            return start
        try:
            return max(last_values) + 1
        except TypeError:
            raise TypeError("unable to sort non-numeric values") from None

    @classmethod
    def _missing_(cls, value):
        return None

    def __setattr__(self, name, value):
        if name in ("name", "value"):
            raise AttributeError(f"<enum 'Enum'> cannot set attribute {name!r}")
        object.__setattr__(self, name, value)

    def __repr__(self):
        return f"<{type(self).__name__}.{self._name_}: {self._value_!r}>"

    def __str__(self):
        return f"{type(self).__name__}.{self._name_}"

    def __format__(self, format_spec):
        return str.__format__(str(self), format_spec)

    def __dir__(self):
        return sorted({"name", "value", "__class__", "__doc__", "__module__"}
                      | {name for one in type(self).__mro__ for name in one.__dict__
                         if name[:1] != "_" and name not in self._member_map_})

    def __copy__(self):
        return self

    def __deepcopy__(self, memo):
        return self


class ReprEnum(Enum):
    pass


class IntEnum(int, ReprEnum):
    pass


class StrEnum(str, ReprEnum):
    def __new__(cls, *values):
        if len(values) > 3:
            raise TypeError(f"too many arguments for str(): {values!r}")
        if not isinstance(values[0], str):
            raise TypeError(f"{values[0]!r} is not a string")
        value = str(*values)
        self = str.__new__(cls, value)
        self._value_ = value
        return self

    @staticmethod
    def _generate_next_value_(name, start, count, last_values):
        return name.lower()


def _bits(value):
    while value:
        low = value & -value
        yield low
        value ^= low


class Flag(Enum):
    _boundary_ = STRICT
    _flag_mask_ = 0

    @staticmethod
    def _generate_next_value_(name, start, count, last_values):
        if not last_values:
            return start if start is not None else 1
        highest = max(last_values)
        if not isinstance(highest, int):
            raise TypeError(f"invalid flag value {highest!r}")
        return 1 << highest.bit_length()

    @classmethod
    def _missing_(cls, value):
        if not isinstance(value, int):
            raise ValueError(f"{value!r} is not a valid {cls.__qualname__}")
        mask = cls._flag_mask_
        every = (1 << mask.bit_length()) - 1
        given = value
        if value < 0:
            value = value & every if cls._boundary_ != KEEP else value + max(every + 1, 1 << (~value).bit_length())
        unknown = value & ~mask
        if unknown:
            if cls._boundary_ == STRICT:
                size = max(value.bit_length(), every.bit_length())
                raise ValueError(f"{cls!r} invalid value {given!r}\n    given {_shown(given, size)}\n"
                                 f"  allowed {_shown(mask, size)}")
            if cls._boundary_ == CONFORM:
                value &= mask
            elif cls._boundary_ == EJECT:
                return value
        found = cls._value2member_map_.get(value)
        if found is not None:
            return found
        if cls._member_type_ is object:
            made = object.__new__(cls)
        else:
            made = cls._member_type_.__new__(cls, value)
        names = []
        rest = value
        for one in cls:
            if one._value_ & value:
                names.append(one._name_)
                rest &= ~one._value_
        if rest and value:
            names.append(str(rest))
        made._name_ = "|".join(names) or None
        made._value_ = value
        cls._value2member_map_[value] = made
        return made

    def __contains__(self, other):
        if not isinstance(other, type(self)):
            raise TypeError(f"unsupported operand type(s) for 'in': {type(other).__qualname__!r} and "
                            f"{type(self).__qualname__!r}")
        return other._value_ & self._value_ == other._value_

    def __iter__(self):
        for one in type(self):
            if one._value_ & self._value_:
                yield one

    def __len__(self):
        return self._value_.bit_count()

    def __bool__(self):
        return bool(self._value_)

    def __repr__(self):
        if self._name_ is None:
            return f"<{type(self).__name__}: {self._value_!r}>"
        return f"<{type(self).__name__}.{self._name_}: {self._value_!r}>"

    def __str__(self):
        if self._name_ is None:
            return f"{type(self).__name__}({self._value_!r})"
        return f"{type(self).__name__}.{self._name_}"

    def _other(self, other):
        if isinstance(other, type(self)):
            return other._value_
        if self._member_type_ is not object and isinstance(other, self._member_type_):
            return other
        return None

    def __or__(self, other):
        value = self._other(other)
        return NotImplemented if value is None else type(self)._find(self._value_ | value)

    def __and__(self, other):
        value = self._other(other)
        return NotImplemented if value is None else type(self)._find(self._value_ & value)

    def __xor__(self, other):
        value = self._other(other)
        return NotImplemented if value is None else type(self)._find(self._value_ ^ value)

    __ror__, __rand__, __rxor__ = __or__, __and__, __xor__

    def __invert__(self):
        if self._boundary_ == KEEP:
            return type(self)._find(~self._value_)
        return type(self)._find(self._flag_mask_ & ~self._value_)


def _shown(value, size):
    if value < 0:
        return "0b1 " + bin((1 << size) + value)[2:].rjust(size, "1")
    return "0b0 " + bin(value)[2:].rjust(size, "0")


class IntFlag(int, ReprEnum, Flag, boundary=KEEP):
    pass


def unique(enumeration):
    same = [(name, one._name_) for name, one in enumeration._member_map_.items() if name != one._name_]
    if same:
        shown = ", ".join([f"{alias} -> {name}" for alias, name in same])
        raise ValueError(f"duplicate values found in {enumeration!r}: {shown}")
    return enumeration


def global_enum(cls):
    return cls
