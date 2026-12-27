print("%s %d %5d|%-5d|%05d %+d" % ("a", 1, 2, 3, 4, 5), "%.2f %8.3f %e %g" % (3.14159, 2.5, 12345.678, 0.0001), "%x %X %o %#x" % (255, 255, 8, 255), "%c%c" % (65, "b"), "%r %a" % ("a", "é"), "100%%", "%d%%" % 5)
print("%(name)s is %(age)d" % {"name": "Al", "age": 5}, "%s" % (1,), "%s" % [1, 2], "%5s|%-5s|%.2s" % ("a", "b", "cde"), "%*d" % (5, 3), "%s %s" % ("a", (1, 2)), "%i" % 5, "%5.1f|" % 2.25, "%s" % 1.0, "% d" % 5)
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: "%d" % "a"); t(lambda: "%s %s" % 1); t(lambda: "%s" % (1, 2)); t(lambda: "%y" % 1); t(lambda: "%(a)s" % {}); t(lambda: "%(a)s" % 1); t(lambda: "%f" % "a"); t(lambda: "%" % 1); t(lambda: "a" % 1); t(lambda: "%c" % "ab"); t(lambda: "%x" % 1.5); t(lambda: "" % {"a": 1})
