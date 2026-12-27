import json
v = {"a": 1, "b": [1.5, None, True], "c": {"d": "é\n\"q\""}, "e": [], "f": {}, "g": (1, 2)}
print(json.dumps(v)); print(json.dumps(v, indent=2)); print(json.dumps(v, ensure_ascii=False, separators=(",", ":"))); print(json.dumps({"b": 1, "a": {"d": 1, "c": 2}}, sort_keys=True, indent="\t"))
print(json.dumps({1: 2, None: 3, True: 4, 1.5: 5}), json.dumps("a/b\\\t\x01\x7f🎉"), json.dumps([1e100, 1e16, 0.1, -0.0, 10 ** 20]), json.dumps(float("inf")), json.dumps(5), json.dumps(None), json.dumps([]), json.dumps([], indent=2), json.dumps([[]], indent=1))
print(json.loads('{"a": [1, 2.5, -3e2, true, false, null, "x\\u00e9\\n\\ud83c\\udf89"], "b": {}}'), json.loads(" [1 , 2 ] "), json.loads('"a"'), json.loads("12345678901234567890"), json.loads("[NaN, Infinity, -Infinity]"), json.loads('{"a": 1, "a": 2}'), json.loads(b'[1]'), type(json.loads("1.0")))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
for bad in ["", "[1,", "[1 2]", "{a: 1}", "{'a': 1}", '{"a" 1}', '{"a": 1,}', "[1,]", '"abc', "nul", "01", "[1] x", '"\\q"', '"\t"', '{"a": }', "-", "[", "{", '{"a"', "\n\n  [1,\n 2 3]", '"\\u12"']:
    t(lambda: json.loads(bad))
t(lambda: json.dumps({1, 2})); t(lambda: json.dumps({(1, 2): 3})); t(lambda: json.dumps(object)); t(lambda: json.loads(5)); t(lambda: json.dumps(float("nan"), allow_nan=False)); t(lambda: json.loads(None)); t(lambda: json.dumps({"a": [b"x"]}))
class C:
    def __init__(self): self.x = 1
print(json.dumps([C(), {"k": C()}], default=lambda o: o.__dict__), json.dumps({"s": {3}}, default=list), json.dumps({(1, 2): 1, "a": 2}, skipkeys=True))
t(lambda: json.dumps(C()))
print(json.loads('{"a": {"b": 1}}', object_hook=lambda d: list(d.items())), json.loads("[1.5, 2]", parse_float=str, parse_int=lambda s: int(s) * 10), json.loads('{"b":1,"a":2}', object_pairs_hook=lambda p: p))
l = []; l.append(l); t(lambda: json.dumps(l))
try:
    json.loads("[1,\n2,\n x]")
except json.JSONDecodeError as e: print(e.msg, e.pos, e.lineno, e.colno, isinstance(e, ValueError))
from enum import IntEnum
class E(IntEnum): A = 1
print(json.dumps({"e": E.A, E.A: 2}), json.loads(json.dumps(v)) == {**v, "g": [1, 2]})
