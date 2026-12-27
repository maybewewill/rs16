print("{} {}".format(1, 2), "{1} {0}".format("a", "b"), "{a} {b}".format(a=1, b=2))
print("{:.1f}".format(2.25), "{:>5}|{:<5}|{:^5}|".format("a", "b", "c"))
print("{0:.2f} {0:e} {0!r}".format(3.14159), "{:,}".format(1000000))
print("{0[1]} {1[k]} {2.real}".format([1, 2], {"k": "v"}, 5))
print("{:{}}|{:{w}.{p}f}".format("a", 5, 3.14159, w=8, p=2))
print("{{}} {{{}}}".format(1))
print("{:05d} {:x} {:08.3f} {:+d}".format(42, 255, 3.14159, 7))
class P:
    x = 5
    def __format__(self, spec):
        return "P<" + spec + ">"
    def __str__(self):
        return "str"
print("{:abc} {} {!s} {.x}".format(P(), P(), P(), P()), f"{P():zz}")
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: "{} {}".format(1))
t(lambda: "{a}".format(b=1))
t(lambda: "{:d}".format("a"))
t(lambda: "{:.2f}".format("a"))
t(lambda: "{:z}".format(1))
t(lambda: "{".format(1))
t(lambda: "}".format(1))
t(lambda: "{} {0}".format(1, 2))
t(lambda: "{:.2d}".format(5))
t(lambda: "{:s}".format(5))
t(lambda: "{:,}".format("a"))
t(lambda: format(1.5, "d"))
t(lambda: format([1], ">10"))
t(lambda: "{a.b}".format(a=1))
print(format(5, ">4"), format("a", "^5"), format(3.5), format(None), "{name}".format_map({"name": "x"}))
