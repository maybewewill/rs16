import json
d = {"name": "al", "n": [1, 2.5, None, True], "deep": {"x": {}, "y": []}, "ü": "é\n\"q\"", "t": (1, 2)}
print(json.dumps(d)); print(json.dumps(d, indent=2, ensure_ascii=False)); print(json.dumps(d, sort_keys=True, separators=(",", ":"))); print(json.dumps({1: "a", None: 2, True: 3, 1.5: 4}), json.dumps("a/b\t\x01"), json.dumps([]), json.dumps({}, indent=4), json.dumps([1, [2]], indent=1), json.dumps(1e100), json.dumps(float("inf")), json.dumps([1], indent="\t"))
x = json.loads('{"a": [1, 2.0, -3e2, "x\\u00e9\\n", null, true, false], "b": {"c": []}}'); print(x, type(x["a"][1]).__name__, json.loads("5"), json.loads('"s"'), json.loads(" [ ] "), json.loads(json.dumps(d)) == {**d, "t": [1, 2]})
for t in ("", "{", '{"a" 1}', "[1,]", "nope", "[1] 2", "{'a': 1}", '{"a": 1,}', '"abc', "01"):
    try: print(json.loads(t))
    except json.JSONDecodeError as e: print(type(e).__name__, e)
for v in ({1, 2}, object, {(1, 2): 3}):
    try: json.dumps(v)
    except TypeError as e: print(e)
class P:
    def __init__(self): self.x = 1
print(json.dumps({"p": P()}, default=lambda o: vars(o)), json.loads('{"a": 1}', object_hook=lambda d: list(d.items())))
