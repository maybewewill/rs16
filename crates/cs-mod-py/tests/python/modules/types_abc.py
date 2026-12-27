import types
from collections.abc import Iterable, Mapping, Sequence, Callable, Iterator, Hashable, MutableMapping, Sized, Generator
n = types.SimpleNamespace(a=1, b="x"); n.c = [2]; print(n, n.a, n == types.SimpleNamespace(a=1, b="x", c=[2]), vars(n))
print([isinstance(x, Iterable) for x in ([], "a", 5, {}, iter([]), (i for i in []))], [isinstance(x, Mapping) for x in ({}, [])], [isinstance(x, Sequence) for x in ([], (), "a", {}, {1}, range(2))], isinstance(len, Callable), isinstance(5, Callable), isinstance(iter([]), Iterator), isinstance([], Iterator), isinstance([], Hashable), isinstance((), Hashable), isinstance({}, Sized), isinstance((i for i in []), Generator))
class M(MutableMapping):
    def __init__(self): self.d = {}
    def __getitem__(self, k): return self.d[k]
    def __setitem__(self, k, v): self.d[k] = v
    def __delitem__(self, k): del self.d[k]
    def __iter__(self): return iter(self.d)
    def __len__(self): return len(self.d)
m = M(); m["a"] = 1; m.update(b=2); print(dict(m), m.get("z", 5), "a" in m, list(m.items()), m.pop("a"), len(m), m.setdefault("q", 7), list(m.keys()), m == {"b": 2, "q": 7})
def f(): pass
print(isinstance(f, types.FunctionType), isinstance(len, types.BuiltinFunctionType), isinstance((x for x in []), types.GeneratorType), types.MappingProxyType({"a": 1})["a"], types.NoneType)
class S(Sequence):
    def __getitem__(self, i): return [1, 2, 3][i]
    def __len__(self): return 3
s = S(); print(list(s), 2 in s, s.index(3), s.count(1), list(reversed(s)))
try:
    class Bad(Mapping): pass
    Bad()
except TypeError as e: print(e)
