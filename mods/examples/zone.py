# Example for `Zone`: a place on the map that knows who is in it.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /healhere (admins with the flag h) makes a place around the admin where players are healed.
#   It is there until the map ends.

from cs16 import mod, HookAction, Zone


@mod.info(id="example_zone", version="1.0.0", permissions=["entities", "messages", "commands"])
def _meta():
    pass


heal = Zone("heal")


@heal.on_enter
def enter(player):
    player.chat("You are healed here")


@heal.on_inside(every=1.0)
def inside(player):
    player.health = min(player.health + 5, 100)
    heal.show(player, seconds=1.0)      # the edges, for this player only


@heal.on_leave
def leave(player):
    player.chat("You left the place of healing")


@mod.chat_command("/healhere")
def heal_here(player, args):
    if not player.has_flag("h"):
        player.chat("This is only for admins")
        return HookAction.SUPERCEDE
    x, y, z = player.origin
    heal.add((x - 64, y - 64, z - 40), (x + 64, y + 64, z + 60))
    return HookAction.SUPERCEDE
