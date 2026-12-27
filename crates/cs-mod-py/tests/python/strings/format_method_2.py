print("{} {}".format(1, 2), "{1} {0}".format(1, 2), "{a} {b}".format(a=1, b=2), "{0} {a}".format(1, a=2), "{:>5}|{:<5}|{:^5}|".format("a", "b", "c"), "{:.3f}".format(1 / 3), "{:,}".format(10 ** 6), "{0[1]} {0[0]}".format([1, 2]), "{0[k]}".format({"k": 5}), "{0.real}".format(7), "{!r}".format("a"), "{:{w}}|".format("a", w=4), "{{}}".format(), "{0}{0}".format("x"), "{:08.3f}".format(3.14159), "{:+d}".format(5))
print("{:%Y}".format(__import__("datetime").date(2024, 1, 1)) if False else "", "{a[x]}".format(a={"x": 1}), "{:>10}".format(str([1])), "{:s}".format("x"), "{0:>{1}}".format("a", 5), "{x:{y}}".format(x=1, y=3), "{n:*>+9,}".format(n=1234))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: "{} {}".format(1)); t(lambda: "{a}".format()); t(lambda: "{:d}".format("a")); t(lambda: "{:d}".format(1.5)); t(lambda: "{".format()); t(lambda: "}".format()); t(lambda: "{0} {}".format(1, 2)); t(lambda: "{:z}".format("a")); t(lambda: "{0.x}".format(1)); t(lambda: "{:>5}".format(None)); t(lambda: "{:5}".format([1])); t(lambda: format("a", "05d")); t(lambda: "{!x}".format(1)); t(lambda: f"{'a':.2f}"); t(lambda: f"{5:.2s}")
