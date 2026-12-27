# Letters that have more than two forms, or change into several.
def show(text):
    return " ".join("%x" % ord(c) for c in text) or "-"


for c in "ŉßﬁıİςΣǅǆǄǈǋǲµſẞΐև":
    row = [c.upper(), c.lower(), c.title(), c.casefold(), c.swapcase(), c.capitalize()]
    print(show(c), "|", " | ".join(show(x) for x in row), "|", c.istitle(), c.isupper(), c.islower())

# Greek with a small iota, Georgian, Cherokee.
for start, end in ((0x1F80, 0x2000), (0x10D0, 0x1100), (0x13A0, 0x1400), (0xAB70, 0xABC0), (0x1C90, 0x1CC0)):
    line = []
    for n in range(start, end):
        c = chr(n)
        if c.upper() == c.lower() == c:
            continue
        row = [c.title(), c.casefold(), c.swapcase(), (c + c).title(), (c + c).capitalize()]
        line.append("%x: " % n + "|".join(show(x) for x in row) + " %d" % c.istitle())
        if len(line) == 8:
            print("; ".join(line))
            line = []
    print("; ".join(line))

print("ŉ ŉa aŉ".title(), "ǆungla Ǆ ǆ".title(), "Straße ﬁn".swapcase())
print("STRASSE".casefold() == "straße".casefold(), "ΌΣΟΣ".casefold() == "όσος".casefold())
print("ΌΣΟΣ".lower(), "ΌΣΟΣ".title(), "ΌΣΟΣ".swapcase(), "ΌΣΟΣ".capitalize())
print("Σ ΑΣ. ΑΣ.Α ΑΣΑ Σ1Σ ΑΣ'Α 1Σ".title(), "|", "Σ ΑΣ. ΑΣ.Α ΑΣΑ Σ1Σ 1Σ".swapcase(), "|", "ΣΑΣ ΑΣΑΣ".capitalize())
print("ΣΣ".capitalize(), "ΣΣ".title(), "AΣ".swapcase(), "Σ".capitalize(), "İstanbul İ".capitalize() == "İstanbul i̇")
print("A\u0301".isidentifier(), "\u0301A".isidentifier(), "a·b".isidentifier(), "a b".isidentifier(), "é1_".isidentifier(), "1a".isidentifier())
marks = "'.:^`,;-_1 \u00ad\u00b7\u00b8\u02b0\u0301\u0345\u0387\u05b0\u0600\u0670\u200b\u2019\u2018\u20dd\u3005\ufe0f"
print("".join(("Α" + m + "Σ").swapcase()[-1] for m in marks), "".join(("ΑΣ" + m + "Α").title()[1] for m in marks))
print(all(("Α" + m + "Σ" + n + "Α").swapcase() == ("Α" + m + "Σ" + n + "Α").lower() for m in marks for n in marks))
for text in ("ΣΑΣ ΣΣ ΑΣ", "ΑΣ'Σ Σ", "İΣ ΑΣİ", "ΣΣΣ", "aΣ\u0301 bΣ\u0301c", "ςΣσΣ", "ẞΣ ŉΣ"):
    print([ascii(way(text)) for way in (str.title, str.capitalize, str.swapcase, str.lower)])
print(ascii([repr("e\u0301"), repr("\u0301"), repr("\u200d\u00ad\u0600"), repr("\ufe0f\u20dd\u3164")]), len(repr("e\u0301" * 50)))
signs = "aé²Ⅷ①Ⓐ\u0301\u0345\u20dd\u3164\u200d٣一ªˆ·_ 🎯"
for ask in (str.isalpha, str.isalnum, str.isprintable, str.isnumeric, str.isidentifier):
    print(ask.__name__, "".join(str(int(ask(c))) for c in signs), "".join(str(int(ask("a" + c))) for c in signs if c != "\u20dd"))
print(ascii("aé\u0301一🎯\x00\x7f\xff"))
print(int("\U00010d30\U00010d31\U00010d39"), "\u0915\u093e".isalpha(), "\u0915".isalpha(), "\u1715".isprintable(), "a\u203fb".isidentifier())
