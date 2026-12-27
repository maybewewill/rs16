"""A small calculator: tokens, a tree of dataclasses, and match to work it out."""
from __future__ import annotations
from dataclasses import dataclass
import math
import re


class ParseError(ValueError):
    def __init__(self, message, position):
        super().__init__(f"{message} at {position}")
        self.position = position


@dataclass
class Num:
    value: float


@dataclass
class Name:
    name: str


@dataclass
class Unary:
    op: str
    right: Node


@dataclass
class Binary:
    op: str
    left: Node
    right: Node


@dataclass
class Call:
    name: str
    args: list[Node]


Node = Num | Name | Unary | Binary | Call
TOKEN = re.compile(r"\s*(?:(\d+\.?\d*)|(\w+)|(.))")
POWER = {"+": 1, "-": 1, "*": 2, "/": 2, "%": 2, "^": 3}


class Parser:
    def __init__(self, text):
        self.tokens = [(m.lastindex, m[m.lastindex], m.start(m.lastindex)) for m in TOKEN.finditer(text)
                       if m.lastindex]
        self.at = 0
        self.end = len(text)

    @property
    def next(self):
        return self.tokens[self.at] if self.at < len(self.tokens) else (0, "end", self.end)

    def take(self, wanted=None):
        kind, text, place = self.next
        if wanted is not None and text != wanted:
            raise ParseError(f"expected {wanted!r}, found {text!r}", place)
        self.at += 1
        return kind, text, place

    def parse(self):
        node = self.expression(0)
        if self.next[0]:
            raise ParseError(f"unexpected {self.next[1]!r}", self.next[2])
        return node

    def expression(self, least):
        left = self.atom()
        while (power := POWER.get(self.next[1], 0)) > least:
            _, op, _ = self.take()
            left = Binary(op, left, self.expression(power - (op == "^")))
        return left

    def atom(self):
        kind, text, place = self.take()
        match kind, text:
            case 1, number:
                return Num(float(number))
            case 2, name if self.next[1] == "(":
                self.take("(")
                args = []
                while self.next[1] != ")":
                    args.append(self.expression(0))
                    if self.next[1] == ",":
                        self.take()
                self.take(")")
                return Call(name, args)
            case 2, name:
                return Name(name)
            case 3, "-":
                return Unary("-", self.expression(2))
            case 3, "(":
                inner = self.expression(0)
                self.take(")")
                return inner
        raise ParseError(f"unexpected {text!r}", place)


FUNCTIONS = {"sqrt": math.sqrt, "max": max, "min": min, "round": lambda x, n=0: round(x, int(n))}


def work_out(node, names):
    match node:
        case Num(value):
            return value
        case Name(name) if name in names:
            return names[name]
        case Name(name):
            raise NameError(f"unknown name {name}")
        case Unary("-", right):
            return -work_out(right, names)
        case Binary(op, left, right):
            a, b = work_out(left, names), work_out(right, names)
            return {"+": lambda: a + b, "-": lambda: a - b, "*": lambda: a * b, "/": lambda: a / b,
                    "%": lambda: a % b, "^": lambda: a ** b}[op]()
        case Call(name=name, args=args):
            return FUNCTIONS[name](*(work_out(a, names) for a in args))


for text in ["1 + 2 * 3", "(1 + 2) * 3", "2 ^ 3 ^ 2", "-x ^ 2 + 1", "sqrt(16) / max(1, 2, y)", "7 % 4 - -1",
             "1 +", "2 * (3 + 4", "1 / 0", "z", "foo(1)", "3 $ 4", "round(10 / 3, 2)"]:
    try:
        tree = Parser(text).parse()
        print(f"{text} = {work_out(tree, {'x': 3, 'y': 8}):g}")
    except (ParseError, ArithmeticError, LookupError, NameError) as e:
        print(f"{text!r}: {type(e).__name__}: {e}")
print(Parser("a * -2").parse())
print(Parser("a * -2").parse() == Binary("*", Name("a"), Unary("-", Num(2.0))))
