import textwrap, statistics
s = "The quick brown fox jumped over the lazy dog and ran away from the well-known farmer."
print(textwrap.wrap(s, 20)); print(textwrap.fill(s, 30)); print(textwrap.shorten(s, 30)); print(repr(textwrap.dedent("""
    a
      b

    c
    """)), repr(textwrap.indent("a\n\nb", "> ")), textwrap.wrap("abcdefghij klm", 4), textwrap.wrap(""), textwrap.fill("a b c", 3, initial_indent="* ", subsequent_indent="  "))
d = [1, 2, 3, 4, 4]; print(statistics.mean(d), statistics.median(d), statistics.mode(d), round(statistics.stdev(d), 9), round(statistics.pstdev(d), 9), statistics.median([1, 2, 3, 4]), statistics.mean([1, 3]), statistics.mean([1.5, 2.5]), round(statistics.variance(d), 9), statistics.multimode("aabb"), statistics.fmean([1, 2]), statistics.median_low([1, 2, 3, 4]), statistics.quantiles([1, 2, 3, 4, 5]), round(statistics.harmonic_mean([40, 60]), 9))
for f in (statistics.mean, statistics.median, statistics.mode, statistics.stdev):
    try:
        f([])
    except statistics.StatisticsError as e: print(e)
