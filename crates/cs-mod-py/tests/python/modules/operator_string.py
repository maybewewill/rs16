import operator, string
print(operator.add(1, 2), operator.itemgetter(1)([5, 6]), operator.itemgetter("a", "b")({"a": 1, "b": 2}), operator.attrgetter("real")(5), operator.methodcaller("upper")("a"), sorted([(1, 3), (2, 1)], key=operator.itemgetter(1)), operator.mul(3, 4), operator.not_(1), operator.contains([1], 1), operator.truediv(1, 2), operator.neg(3))
print(string.ascii_letters, string.digits, string.punctuation, string.ascii_lowercase, string.hexdigits, repr(string.whitespace), string.capwords("hello big world"), string.Template("$a and ${b} $$").substitute(a=1, b="x"), string.Template("$a $z").safe_substitute(a=1))
try:
    string.Template("$a $z").substitute(a=1)
except KeyError as e: print(repr(e))
class P:
    def __init__(self, n, a): self.name, self.age = n, a
    def __repr__(self): return self.name
ps = [P("b", 2), P("a", 2), P("c", 1)]; print(sorted(ps, key=operator.attrgetter("age", "name")), max(ps, key=operator.attrgetter("age")), sum(map(operator.attrgetter("age"), ps)))
