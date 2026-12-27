"""The module `functools`."""

from _native import is_function as _is_function

WRAPPER_ASSIGNMENTS = ("__module__", "__name__", "__qualname__", "__doc__")
WRAPPER_UPDATES = ("__dict__",)


def update_wrapper(wrapper, wrapped, assigned=WRAPPER_ASSIGNMENTS, updated=WRAPPER_UPDATES):
    for name in assigned:
        value = getattr(wrapped, name, wrapper)
        if value is not wrapper:
            setattr(wrapper, name, value)
    if updated:
        for name, value in getattr(wrapped, "__dict__", {}).items():
            setattr(wrapper, name, value)
    wrapper.__wrapped__ = wrapped
    return wrapper


def wraps(wrapped, assigned=WRAPPER_ASSIGNMENTS, updated=WRAPPER_UPDATES):
    def wrap(wrapper):
        return update_wrapper(wrapper, wrapped, assigned, updated)

    return wrap


class partial:
    def __new__(cls, func, /, *args, **keywords):
        if not callable(func):
            raise TypeError("the first argument must be callable")
        if isinstance(func, partial):
            args = func.args + args
            keywords = {**func.keywords, **keywords}
            func = func.func
        self = object.__new__(cls)
        self.func, self.args, self.keywords = func, args, keywords
        return self

    def __call__(self, /, *args, **keywords):
        if self.keywords:
            keywords = {**self.keywords, **keywords}
        return self.func(*self.args, *args, **keywords)

    def __repr__(self):
        parts = [repr(self.func), *map(repr, self.args)]
        parts += [f"{name}={value!r}" for name, value in self.keywords.items()]
        return f"functools.partial({', '.join(parts)})"


class partialmethod:
    def __init__(self, func, /, *args, **keywords):
        self.func, self.args, self.keywords = func, args, keywords

    def __get__(self, obj, cls=None):
        func = self.func
        if hasattr(func, "__get__"):
            func = func.__get__(obj, cls)
        elif obj is not None:
            func = partial(func, obj)
        return partial(func, *self.args, **self.keywords)


_NOTHING = object()


def reduce(function, iterable, /, initial=_NOTHING):
    items = iter(iterable)
    if initial is _NOTHING:
        initial = next(items, _NOTHING)
        if initial is _NOTHING:
            raise TypeError("reduce() of empty iterable with no initial value")
    for item in items:
        initial = function(initial, item)
    return initial


def cmp_to_key(mycmp):
    class K:
        __slots__ = ("obj",)
        __hash__ = None

        def __init__(self, obj):
            self.obj = obj

        def __lt__(self, other):
            return mycmp(self.obj, other.obj) < 0

        def __gt__(self, other):
            return mycmp(self.obj, other.obj) > 0

        def __eq__(self, other):
            return mycmp(self.obj, other.obj) == 0

        def __le__(self, other):
            return mycmp(self.obj, other.obj) <= 0

        def __ge__(self, other):
            return mycmp(self.obj, other.obj) >= 0

    return K


class _CacheInfo(tuple):
    __slots__ = ()
    hits = property(lambda self: self[0])
    misses = property(lambda self: self[1])
    maxsize = property(lambda self: self[2])
    currsize = property(lambda self: self[3])

    def __repr__(self):
        return "CacheInfo(hits=%r, misses=%r, maxsize=%r, currsize=%r)" % tuple(self)


# A plugin has little memory: so many results are kept where Python would keep all.
def lru_cache(maxsize=128, typed=False):
    if callable(maxsize):
        return _cached(maxsize, 128, typed)
    if maxsize is not None:
        if not isinstance(maxsize, int):
            raise TypeError("Expected first argument to be an integer, a callable, or None")
        maxsize = max(maxsize, 0)
    return lambda func: _cached(func, maxsize, typed)


def cache(user_function, /):
    return _cached(user_function, None, False)


def _cached(func, maxsize, typed):
    kept = {}
    hits = misses = 0

    def wrapper(*args, **kwds):
        nonlocal hits, misses
        key = args
        if kwds:
            key = (args, tuple(kwds.items()))
        if typed:
            key = (key, tuple([type(one) for one in args]),
                   tuple([type(one) for one in kwds.values()]))
        value = kept.get(key, _NOTHING)
        if value is not _NOTHING:
            hits += 1
            if maxsize is not None:
                del kept[key]
                kept[key] = value
            return value
        misses += 1
        value = func(*args, **kwds)
        if maxsize == 0:
            return value
        if key not in kept and maxsize is not None and len(kept) >= maxsize:
            del kept[next(iter(kept))]
        kept[key] = value
        return value

    def cache_info():
        return _CacheInfo((hits, misses, maxsize, len(kept)))

    def cache_clear():
        nonlocal hits, misses
        hits = misses = 0
        kept.clear()

    wrapper.cache_info = cache_info
    wrapper.cache_clear = cache_clear
    wrapper.cache_parameters = lambda: {"maxsize": maxsize, "typed": typed}
    return update_wrapper(wrapper, func)


class cached_property:
    def __init__(self, func):
        self.func = func
        self.attrname = None
        self.__doc__ = func.__doc__

    def __set_name__(self, owner, name):
        if self.attrname is None:
            self.attrname = name
        elif name != self.attrname:
            raise TypeError("Cannot assign the same cached_property to two different names "
                            f"({self.attrname!r} and {name!r}).")

    def __get__(self, instance, owner=None):
        if instance is None:
            return self
        if self.attrname is None:
            raise TypeError("Cannot use cached_property instance without calling __set_name__ on it.")
        # The object keeps the value, and the next time it is found there.
        kept = instance.__dict__
        if self.attrname not in kept:
            kept[self.attrname] = self.func(instance)
        return kept[self.attrname]


def total_ordering(cls):
    names = ["__lt__", "__le__", "__gt__", "__ge__"]
    roots = [name for name in names if getattr(cls, name, None) is not getattr(object, name, None)]
    if not roots:
        raise ValueError("must define at least one ordering operation: < > <= >=")
    root = "__lt__" if "__lt__" in roots else "__le__" if "__le__" in roots else \
        "__gt__" if "__gt__" in roots else "__ge__"
    ask = getattr(cls, root)

    def made(name):
        # What `a name b` is, by the answer `a root b` and whether they are equal.
        def compare(self, other):
            answer = ask(self, other)
            if answer is NotImplemented:
                return answer
            strict = root in ("__lt__", "__gt__")
            same_way = root[2] == name[2]
            if same_way:
                return answer or self == other if strict else answer and self != other
            if name[3] == "t":
                return not answer and self != other if strict else not answer
            return not answer if strict else not answer or self == other

        compare.__name__ = name
        return compare

    for name in names:
        if name not in roots:
            setattr(cls, name, made(name))
    return cls


def singledispatch(func):
    known = {object: func}

    def dispatch(cls):
        for one in cls.__mro__:
            if one in known:
                return known[one]
        for one, func in known.items():
            if issubclass(cls, one) and one is not object:
                return func
        return known[object]

    def register(cls, func=None):
        if func is not None:
            known[cls] = func
            return func
        if isinstance(cls, type):
            return lambda func: register(cls, func)
        raise TypeError("singledispatch: give the class to `register(...)`: annotations are not "
                        "looked at in plugins")

    def wrapper(*args, **kw):
        if not args:
            raise TypeError(f"{func.__name__} requires at least 1 positional argument")
        return dispatch(type(args[0]))(*args, **kw)

    wrapper.register = register
    wrapper.dispatch = dispatch
    wrapper.registry = known
    return update_wrapper(wrapper, func)
