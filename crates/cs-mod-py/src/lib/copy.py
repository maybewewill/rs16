"""The module `copy`."""


class Error(Exception):
    pass


error = Error


def copy(x):
    cls = type(x)
    if cls in (list, dict, set):
        return x.copy()
    own = getattr(cls, "__copy__", None)
    if own is not None:
        return own(x)
    if isinstance(x, type) or not hasattr(x, "__dict__") or callable(x) and not hasattr(cls, "__call__"):
        return _bare(x) if isinstance(x, (list, dict, set)) or _slots(cls) else x
    new = _bare(x)
    new.__dict__.update(x.__dict__)
    return new


def _slots(cls):
    names = []
    for one in cls.__mro__:
        found = one.__dict__.get("__slots__", ())
        names += [found] if isinstance(found, str) else found
    return names


def _bare(x):
    """A new object of the same class, with the items and the slots but without `__dict__`."""
    cls = type(x)
    if isinstance(x, tuple):
        new = tuple.__new__(cls, x)
    elif isinstance(x, (int, float, str, frozenset)):
        for base in (int, float, str, frozenset):
            if isinstance(x, base):
                new = base.__new__(cls, x)
                break
    elif isinstance(x, BaseException):
        new = cls.__new__(cls, *x.args)
        new.args = x.args
    else:
        new = cls.__new__(cls)
        if isinstance(x, dict):
            dict.update(new, x)
        elif isinstance(x, list):
            list.extend(new, x)
        elif isinstance(x, set):
            set.update(new, x)
    for name in _slots(cls):
        if hasattr(x, name):
            object.__setattr__(new, name, getattr(x, name))
    return new


def deepcopy(x, memo=None):
    cls = type(x)
    if cls in (int, str, float, bool, type(None), type, range, bytes):
        return x
    if memo is None:
        memo = {}
    done = memo.get(id(x))
    if done is not None:
        return done[0]
    if cls is list:
        new = []
        memo[id(x)] = (new, x)
        for item in x:
            new.append(deepcopy(item, memo))
        return new
    if cls is dict:
        new = {}
        memo[id(x)] = (new, x)
        for key, value in x.items():
            new[deepcopy(key, memo)] = deepcopy(value, memo)
        return new
    if cls in (tuple, set, frozenset) or cls.__name__ == "deque" and not hasattr(x, "__dict__"):
        items = [deepcopy(item, memo) for item in x]
        done = memo.get(id(x))
        if done is not None:
            return done[0]
        if cls is tuple:
            if all(a is b for a, b in zip(items, x)):
                return x
            new = tuple(items)
        elif cls.__name__ == "deque":
            new = cls(items, x.maxlen)
        else:
            new = cls(items)
        memo[id(x)] = (new, x)
        return new
    own = getattr(cls, "__deepcopy__", None)
    if own is not None:
        new = own(x, memo)
        memo[id(x)] = (new, x)
        return new
    if isinstance(x, type) or not (hasattr(x, "__dict__") or _slots(cls)) or \
            callable(x) and not hasattr(cls, "__call__"):
        return x
    if isinstance(x, tuple):
        new = tuple.__new__(cls, [deepcopy(item, memo) for item in x])
    else:
        new = _bare(x)
        memo[id(x)] = (new, x)
        if isinstance(x, dict):
            dict.clear(new)
            for key, value in dict.items(x):
                dict.__setitem__(new, deepcopy(key, memo), deepcopy(value, memo))
        elif isinstance(x, list):
            new[:] = [deepcopy(item, memo) for item in x]
    memo[id(x)] = (new, x)
    for name in _slots(cls):
        if hasattr(x, name):
            object.__setattr__(new, name, deepcopy(getattr(x, name), memo))
    if hasattr(x, "__dict__"):
        for name, value in x.__dict__.items():
            new.__dict__[name] = deepcopy(value, memo)
    return new


def replace(obj, /, **changes):
    own = getattr(type(obj), "__replace__", None)
    if own is None:
        raise TypeError(f"replace() does not support {type(obj).__name__} objects")
    return own(obj, **changes)
