class PluginError(Exception): pass
class NoMoney(PluginError):
    def __init__(self, need, have): super().__init__(f"need {need}, have {have}"); self.need, self.have = need, have
class Quiet(PluginError):
    def __str__(self): return "quiet text"
class Coded(Exception):
    code = 7
    def __init__(self, msg, *, code=None): super().__init__(msg); self.code = code or self.code
for e in (NoMoney(5, 3), Quiet("x"), Coded("m"), Coded("m", code=9), PluginError(), PluginError("a", 2)):
    try: raise e
    except PluginError as x: print("plugin", x, repr(x), x.args, getattr(x, "need", None))
    except Coded as x: print("coded", x, x.code, x.args)
print(issubclass(NoMoney, Exception), NoMoney.__name__, isinstance(Quiet(), PluginError), str(ValueError()), str(ValueError(1)), str(ValueError(1, 2)), repr(KeyError("a")), str(KeyError("a")), ValueError("a") == ValueError("a"))
e = ValueError("note"); e.add_note("more"); print(e.__notes__)
