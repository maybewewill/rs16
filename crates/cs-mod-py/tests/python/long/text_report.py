"""Works through a log of kills and writes tables."""
import re
from collections import Counter, namedtuple
from itertools import groupby
from operator import itemgetter

LOG = """
12:00:01 "Alice<1><STEAM_1><CT>" killed "Bob<2><STEAM_2><TERRORIST>" with "m4a1" (headshot)
12:00:09 "Bob<2><STEAM_2><TERRORIST>" killed "Carol<3><STEAM_3><CT>" with "ak47"
12:01:30 "Alice<1><STEAM_1><CT>" killed "Dave<4><BOT><TERRORIST>" with "deagle" (headshot)
12:01:31 World triggered "Round_End"
12:02:02 "Dave<4><BOT><TERRORIST>" killed "Alice<1><STEAM_1><CT>" with "hegrenade"
12:02:15 "Alice<1><STEAM_1><CT>" killed "Bob<2><STEAM_2><TERRORIST>" with "m4a1"
not a line
"""
Kill = namedtuple("Kill", "time killer victim weapon headshot")
PATTERN = re.compile(
    r'(?P<time>\d\d:\d\d:\d\d) "(?P<killer>\w+)<\d+><\w+><(\w+)>" killed "(?P<victim>\w+)<\d+><\w+><(\w+)>"'
    r' with "(?P<weapon>\w+)"(?P<hs> \(headshot\))?$')


def seconds(clock):
    h, m, s = map(int, clock.split(":"))
    return h * 3600 + m * 60 + s


def parse(text):
    for number, line in enumerate(text.strip().splitlines(), 1):
        found = PATTERN.match(line)
        if not found:
            print(f"line {number} skipped: {line[:20]!r}...")
            continue
        yield Kill(found["time"], found["killer"], found["victim"], found["weapon"], bool(found["hs"]))


kills = list(parse(LOG))
kd = {}
for kill in kills:
    kd.setdefault(kill.killer, [0, 0])[0] += 1
    kd.setdefault(kill.victim, [0, 0])[1] += 1
print(f"{'player':<10}{'k':>3}{'d':>3}{'ratio':>8}")
print("-" * 24)
for name, (k, d) in sorted(kd.items(), key=lambda item: (-item[1][0], item[1][1], item[0])):
    ratio = k / d if d else float(k)
    print(f"{name:<10}{k:>3}{d:>3}{ratio:>8.2f}")
weapons = Counter(kill.weapon for kill in kills)
width = max(map(len, weapons))
for weapon, count in weapons.most_common():
    print(f"{weapon:>{width}} {'#' * count} {count / sum(weapons.values()):.0%}")
rows = sorted((k.killer, k.weapon, k.time) for k in kills)
for killer, group in groupby(rows, key=itemgetter(0)):
    print(killer, [(w, t[-5:]) for _, w, t in group])
gaps = [seconds(b.time) - seconds(a.time) for a, b in zip(kills, kills[1:])]
print(gaps, max(gaps), sum(k.headshot for k in kills), kills[0]._replace(weapon="knife"))
print(re.sub(r"<[^>]*>", "", LOG.strip().split("\n")[0]))
