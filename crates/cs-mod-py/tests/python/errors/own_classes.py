class GameError(Exception): pass
class NotEnough(GameError):
    def __init__(self, need, have):
        super().__init__(f"need {need}, have {have}")
        self.need, self.have = need, have
class Coded(Exception):
    def __str__(self): return "coded " + str(self.args)
class WithDefault(Exception):
    message = "default"
    def __init__(self, message=None): self.message = message or self.message
for error in [GameError("a", 1), GameError(), NotEnough(5, 3), Coded(1, 2), WithDefault(), WithDefault("m"), GameError("x")]:
    try:
        raise error
    except NotEnough as e:
        print("NotEnough", e, e.need, e.have, repr(e), e.args)
    except GameError as e:
        print("GameError", str(e), repr(e), e.args)
    except Exception as e:
        print(type(e).__name__, str(e), repr(e), getattr(e, "message", None))
print(issubclass(NotEnough, Exception), NotEnough.__mro__[1].__name__, isinstance(NotEnough(1, 2), GameError))
try:
    raise GameError
except GameError as e:
    print(repr(e))
try:
    raise 5
except TypeError as e:
    print(e)
try:
    raise "text"
except TypeError as e:
    print(e)
class NotError: pass
try:
    raise NotError()
except TypeError as e:
    print(e)
try:
    try:
        raise ValueError("v")
    except "abc":
        pass
except TypeError as e:
    print(e)
class Multi(ValueError, KeyError): pass
try:
    raise Multi("m")
except KeyError as e:
    print(type(e).__name__, isinstance(e, ValueError), isinstance(e, LookupError))
e = ValueError("kept"); e.extra = 5; e.add_note("note"); print(e.extra, e.__notes__, e.args)
e.args = (1, 2); print(e, repr(e))
