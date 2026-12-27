def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e, "|", type(e).__mro__[1].__name__)
t(lambda: int("x")); t(lambda: {}["k"]); t(lambda: [][1]); t(lambda: nope); t(lambda: "".x); t(lambda: 1 / 0)
t(lambda: 2.0 ** 10000); t(lambda: next(iter(()))); t(lambda: assert_it()); t(lambda: "a".encode("ascii").decode("nope-16"))
def assert_it(): assert 1 == 2, "not equal"
t(assert_it)
def plain(): assert []
t(plain)
def deep(n): return deep(n + 1)
try:
    deep(0)
except RecursionError as e:
    print(type(e).__name__, e)
print([c.__name__ for c in ZeroDivisionError.__mro__], [c.__name__ for c in ModuleNotFoundError.__mro__], [c.__name__ for c in UnicodeDecodeError.__mro__])
try:
    import nothing_here
except ImportError as e:
    print(type(e).__name__, e, e.name)
try:
    raise NotImplementedError("later")
except RuntimeError as e:
    print(repr(e))
try:
    raise StopIteration(5)
except StopIteration as e:
    print(e.value, repr(e))
try:
    {}["a"]
except LookupError as e:
    print(repr(e), str(e), e.args)
print(repr(Exception()), repr(Exception("a")), repr(Exception("a", 1)), str(Exception("a", 1)), str(Exception()), str(KeyError("a")), str(KeyError("a", "b")))
print(ValueError("a") == ValueError("a"), isinstance(ValueError("a"), Exception), bool(ValueError()))
print(OSError(2, "No such"), repr(OSError(2, "No such")), OSError("x"), IOError is OSError, EnvironmentError is OSError, TimeoutError.__mro__[1].__name__)
