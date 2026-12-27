# Repetitions that are too large to count, and what only looks like one.
import re

for pattern in (
    "a{99999999999999999999}", "a{0,99999999999999999999}", "a{99999999999999999999,}",
    "a{4294967295}", "x(b|a{4294967295})", "[]a]a{4294967295}", "[^]]{4294967295}",
):
    try:
        re.compile(pattern)
        print(pattern, "fine")
    except OverflowError as e:
        print(pattern, e)

for pattern in (
    r"a\{99999999999999999999}", "[{99999999999999999999}]+", "[]{99999999999999999999}]+",
    "a{99999999999999999999", "a{x99999999999999999999}", "a{5000}", "(a{300}){3}", "a{,3}", "a{2}",
):
    print(pattern, re.match(pattern, "aaa9{}") is not None, re.fullmatch(pattern, "a{99999999999999999999}") is not None)

# Without the first number it is 0.
for pattern in ("a{,2}", "a{,}", "a{,2}b", "(?:ab){,2}", "[a{,2}]+", r"a\{,2}", "a{}", "a{ ,2}", "a{,2}?", "[]{,2}]+"):
    print(pattern, [re.match(pattern, text) and re.match(pattern, text).group() for text in ("aaaa", "abab", "aab", "a{,2}", "a{}", "a{ ,2}", "]{,")])
print(re.compile("a{,2}").pattern, re.sub("a{,2}", "-", "baaac"), re.findall(r"\d{,3}", "12345"))
print(re.fullmatch("a{,2} # not a{99999999999999999999}\n b", "aab", re.VERBOSE))
