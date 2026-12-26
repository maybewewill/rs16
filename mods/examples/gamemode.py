# Example for `GameMode`: hide and seek. One player of four has to find the others.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /seek      admins start and stop the mode
#
# While a mode runs, the round ends only as the mode says. When it stops, the game has its usual
# rounds back.

from cs16 import mod, GameMode, PlayerClass


@mod.info(id="example_gamemode", version="1.0.0", permissions=["entities", "messages", "commands"])
def _meta():
    pass


seeker = PlayerClass("Seeker", health=200, speed=290, weapons=[], knife_damage=100)
hider = PlayerClass("Hider", speed=260, weapons=[])

# After the freeze time everybody has 20 seconds to hide. When the time of the round is over, the
# hiders have won. Whom a seeker would kill becomes a seeker.
mode = GameMode("Hide and seek", countdown=20, time_wins="hiders", infect=True)
mode.side("hiders", hider, team="ct", text="Nobody has found the hiders!")
mode.side("seekers", seeker, team="t", first=0.25, text="All the hiders are found!")


@mode.on_begin
def begin():
    for player in mode.players("seekers"):
        player.chat("You seek! Catch the others with your knife.")


@mode.on_infect
def found(player, by):
    mod.chat_all(f"{by.name} has found {player.name}")


@mod.chat_command("/seek")
def seek(player, args):
    if not player.has_flag("h"):
        player.chat("This is only for admins")
    elif not mode.stop():
        mode.start()
