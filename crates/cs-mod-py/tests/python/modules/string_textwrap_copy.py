import string, textwrap, copy
print(string.ascii_lowercase, string.digits, string.punctuation, string.capwords("ab cd"), string.Template("$a ${b} $$").substitute(a=1, b=2), string.hexdigits, string.Template("$x $y").safe_substitute(x=1)); print(textwrap.wrap("the quick brown fox jumps", 10), textwrap.fill("a b c d", 3), textwrap.dedent("  a\n    b\n  c"), textwrap.shorten("hello big world", 11), textwrap.indent("a\nb", "- ")); a = [1, [2, {"k": [3]}]]; b, c = copy.copy(a), copy.deepcopy(a); a[1].append(4); a[1][1]["k"].append(5); print(a, b, c); 
class N:
    def __init__(self): self.l = [1]; self.me = self
n = N(); m = copy.deepcopy(n); m.l.append(2); print(n.l, m.l, m.me is m, copy.copy(n).l is n.l)
