import re
print(re.findall(r"\d+", "a1b22c333"), re.sub(r"\s+", " ", "a  b   c"), re.split(r"[,;]", "a,b;c"), bool(re.match(r"a", "ba")), re.search(r"(\w+)@(\w+)", "x me@home y").groups())
m = re.match(r"(?P<key>\w+)=(?P<value>.*)", "name=Bob Lee"); print(m.group("key"), m["value"], m.group(0), m.group(1, 2), m.groupdict(), m.start(2), m.end(), m.span("key"))
print(re.sub(r"(\w)(\w)", r"\2\1", "abcd"), re.sub("a", lambda k: k.group().upper(), "banana", count=2), re.compile(r"x+", re.IGNORECASE).findall("xXaX"), re.fullmatch(r"\d{3}", "123") is not None, re.fullmatch(r"\d{3}", "1234"), re.escape("a.b*c"))
print([x.group() for x in re.finditer(r"[aeiou]", "education")], next(re.finditer("b", "abc")).start(), re.findall(r"(a)(b)?", "abaa"), re.split(r"(-)", "a-b-c"), re.subn("a", "x", "aaa"), re.findall(r"^\w+", "ab\ncd", re.M), re.search("z", "abc"), re.compile("a(b)?"), re.match("a", "abc"))
try:
    re.compile("(")
except re.error as e: print(type(e).__name__)
P = re.compile(r"^(?P<cmd>/\w+)(?:\s+(?P<arg>.+))?$")
for l in ["/give ak47 5", "/help", "nothing"]:
    k = P.match(l); print(k and k.groupdict())
