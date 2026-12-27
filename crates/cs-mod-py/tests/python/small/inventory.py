class Inventory:
    def __init__(self, size): self.size, self._items = size, {}
    def __len__(self): return sum(self._items.values())
    def __contains__(self, n): return self._items.get(n, 0) > 0
    def __getitem__(self, n): return self._items[n]
    def __setitem__(self, n, v):
        if v <= 0: self._items.pop(n, None)
        else: self._items[n] = v
    def __delitem__(self, n): del self._items[n]
    def __iter__(self): return iter(sorted(self._items))
    def __iadd__(self, n):
        if len(self) >= self.size: raise OverflowError(f"no room for {n}")
        self._items[n] = self._items.get(n, 0) + 1; return self
    def __bool__(self): return len(self) > 0
    def __repr__(self): return f"<{', '.join(f'{n} x{c}' for n, c in self._items.items()) or 'empty'}>"
i = Inventory(3); print(i, bool(i)); i += "nade"; i += "nade"; i += "kit"; print(i, len(i), "kit" in i, "ak" in i, i["nade"], list(i))
try: i += "ak"
except OverflowError as e: print(e)
i["nade"] = 0; del i["kit"]; print(i, not i)
try: i["zz"]
except KeyError as e: print("KeyError", e)
