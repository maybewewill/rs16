# Example for `Prop`: things in the world that players touch and use, and that move.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /crate (admins with the flag h) lets a crate fly in from above. Who opens it with the key E
#   finds money, and the backpack that falls out has a grenade for whoever walks over it.

from cs16 import mod, HookAction, Prop


@mod.info(id="example_prop", version="1.0.0", permissions=["entities", "messages", "commands"])
def _meta():
    pass


# Any model that the clients have. Others go into the folder of the server, players download them.
crate = Prop("models/w_c4.mdl", solid=True, size=(32, 32, 32))
backpack = Prop("models/w_backpack.mdl", falls=True)


@mod.chat_command("/crate")
def drop(player, args):
    if not player.has_flag("h"):
        player.chat("This is only for admins")
        return HookAction.SUPERCEDE
    x, y, z = player.origin
    box = crate.add((x + 400, y, z + 300))
    # A curve through these places in 4 seconds.
    crate.move(box, [(x + 200, y + 100, z + 150), (x + 60, y, z - 30)], seconds=4)
    return HookAction.SUPERCEDE


@crate.on_arrive
def landed(box):
    mod.chat_all("A crate has landed. Open it with E!")


@crate.on_use
def opened(player, box):
    player.add_money(1000)
    player.chat("You find $1000")
    backpack.add(box.origin)
    box.remove()                # when a round starts they go by themselves


@backpack.on_touch
def taken(player, pack):
    player.give_item("weapon_hegrenade")
    pack.remove()
