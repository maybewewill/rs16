# Example for `set_sees`: a player who does not want to see the others, as on climbing maps.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /hide      your own team is gone, with its steps and shots; once more, and it is back

from cs16 import mod, HookAction


@mod.info(id="example_hidden", version="1.0.0", permissions=["entities", "messages", "commands"])
def _meta():
    pass


alone = set()    # the slots of those who hide the others


def look(player):
    for other in mod.players():
        if other.slot != player.slot:
            hide = player.slot in alone and other.team == player.team
            player.set_sees(other, not hide)


@mod.chat_command("/hide")
def hide(player, args):
    if player.slot in alone:
        alone.discard(player.slot)
    else:
        alone.add(player.slot)
    look(player)
    player.chat("Your team is hidden." if player.slot in alone else "You see everybody.")
    return HookAction.SUPERCEDE


@mod.hook("player_spawn", phase="post")
def somebody_new(ev):
    for player in mod.players():
        look(player)


@mod.hook("client_disconnect", phase="post")
def gone(ev):
    alone.discard(ev.slot)
