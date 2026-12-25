# Example for `PlayerData`: values that are kept for each player.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   A kill gives 1 point, a headshot 2. /points shows them, tomorrow too.
#   /quiet turns the message at each kill off and on.

from cs16 import mod, HookAction, PlayerData


@mod.info(id="example_playerdata", version="1.0.0", permissions=["storage", "messages", "commands", "entities"])
def _meta():
    pass


# The names of the values, and what a new player has.
data = PlayerData(points=0, quiet=False)


@mod.hook("player_killed", phase="post")
def on_kill(ev):
    killer = ev.killer
    if killer is None or killer == ev.victim:
        return
    me = data[killer]
    won = 2 if ev.headshot else 1
    me.points += won
    if not me.quiet:
        killer.chat(f"+{won}, now you have {me.points} points")


@mod.chat_command("/points")
def points(player, args):
    player.chat(f"You have {data[player].points} points")
    if not data.saved(player):
        player.chat("You have no id here, so they end when you leave")
    return HookAction.SUPERCEDE


@mod.chat_command("/quiet")
def quiet(player, args):
    me = data[player]
    me.quiet = not me.quiet
    player.chat("Quiet: " + ("on" if me.quiet else "off"))
    return HookAction.SUPERCEDE
