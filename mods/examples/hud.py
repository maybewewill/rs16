# Example for `Hud`: texts on the screen that never overwrite those of other plugins.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   After a kill the killer reads "+1 kill", and everybody sees the best player of the map.

from cs16 import mod, Hud


@mod.info(id="example_hud", version="1.0.0", permissions=["messages"])
def _meta():
    pass


# x and y go from 0 (left, top) to 1 (right, bottom), -1 is the middle.
# The client can show four texts at once. When more want to, the higher priority wins.
best = Hud("best", x=0.01, y=0.25, color=(255, 200, 0), priority=1)
kill = Hud("kill", y=0.6, color=(0, 255, 0), priority=5, fade_out=0.5)

kills = {}


@mod.hook("player_killed", phase="post")
def on_death(ev):
    killer = ev.killer
    if killer is None or killer.slot == ev.victim.slot:
        return
    kills[killer.name] = kills.get(killer.name, 0) + 1
    kill.show(killer, "+1 kill", seconds=2)
    name = max(kills, key=kills.get)
    best.show(None, f"Best: {name} ({kills[name]})")    # None: all players; no time: it stays


@mod.hook("server_activate", phase="post")
def on_map(ev):
    kills.clear()
