print(type(1), type("a"), type(1.5), type(None), type([]), type({}), type(()), type({1}), type(True), type(len), type(lambda: 0), type(int), type(range(1)), type(b""))
print(int, str, isinstance(True, int), isinstance(1, bool), issubclass(bool, int), isinstance(5, object), issubclass(int, object), isinstance(None, type(None)))
print(type(1) == int, type(1) is int, type("a") in (str, int), type(1).__name__, int.__name__, type(type).__name__)
print(bool(""), bool("0"), bool(0.0), bool(None), bool([[]]), int(True), str(True), float(3), bool(range(0)))
print(int(), str(), float(), list(), dict(), tuple(), set(), bool(), bytes())
class A: pass
print(type(A()), A, type(A), type(A()) is A, isinstance(A(), A), isinstance(A, type), A.__name__, A().__class__.__name__)
print(id(5) == id(5), callable(A), hash("a") == hash("a"), hash(1.0) == hash(1), hash(True))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: hash([]))
t(lambda: hash({}))
t(lambda: isinstance(1, "a"))
t(lambda: issubclass(1, int))
t(lambda: type(1)("5"))
t(lambda: object().x)
t(lambda: int.foo)
t(lambda: A.foo)
t(lambda: A().foo)
t(lambda: type("a", (), {})().__class__.__name__)
print(repr(object())[:8], object() == object(), type(object()), type(NotImplemented), NotImplemented, Ellipsis, ..., type(...))
