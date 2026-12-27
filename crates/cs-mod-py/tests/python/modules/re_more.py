import re
print(re.findall(r"\d+", "a1b22"), re.sub(r"(\w)(\d)", r"\2\1", "a1 b2"), re.split(r"\s*,\s*", "a , b,c"), re.match(r"(?P<n>\w+) (?P<v>\d+)", "al 5").groupdict(), bool(re.search("z", "abc")), re.fullmatch(r"\w+", "abc").group(), re.sub("a", lambda m: m.group().upper(), "banana", count=2), [m.span() for m in re.finditer("an", "banana")], re.compile("ab+", re.I).findall("ABB ab"), re.escape("a.b"), re.match(r"(a)(b)?", "a").groups(), re.match(r"(a)(b)?", "a").groups("-"), re.sub(r"^", "> ", "a\nb", flags=re.M), re.findall(r"(\w)=(\d)", "a=1 b=2"), re.search(r"(?<=\$)\d+", "cost $50").group(), re.sub(r"\s+", " ", "a  b \n c"), re.split("(,)", "a,b"))
m = re.search(r"(\w+)@(\w+)\.com", "me: al@site.com!"); print(m.group(0), m.group(1, 2), m[2], m.start(), m.end(2), m.string[:3], m); 
try: re.compile("(")
except re.error as e: print("error")
