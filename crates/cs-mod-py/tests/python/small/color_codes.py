import re
C = {"red": "\x03", "green": "\x04", "team": "\x03"}; t = "{green}Hi {name}{red}!{none}"
print(repr(re.sub(r"\{(\w+)\}", lambda m: C.get(m[1], m[0]), t)), repr(t.replace("{green}", C["green"])), repr("".join(c for c in "a\x03b\x04" if c.isprintable())), t.format_map({**C, "name": "al", "none": ""}) == "\x04Hi al\x03!")
class Safe(dict):
    def __missing__(self, k): return "{" + k + "}"
print("{a} and {b}".format_map(Safe(a=1)))
