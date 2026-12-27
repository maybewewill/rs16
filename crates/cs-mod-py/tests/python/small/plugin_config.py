DEFAULTS = {"slap": 5, "name": "x", "on": True}
class Config(dict):
    def __init__(self, **kw): super().__init__(DEFAULTS); self.update(kw)
    def __getattr__(self, k):
        try: return self[k]
        except KeyError: raise AttributeError(k)
    def set(self, k, text):
        old = self[k]
        self[k] = text.lower() in ("1", "yes", "on") if isinstance(old, bool) else type(old)(text); return self
c = Config(slap=7); print(c.slap, c.name, c.on, c.set("slap", "9").slap, c.set("on", "off").on, c, len(c), isinstance(c, dict), hasattr(c, "zz")); 
try: c.set("slap", "abc")
except ValueError as e: print(e)
try: c.nope
except AttributeError as e: print("no", e)
