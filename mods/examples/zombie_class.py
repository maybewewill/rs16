# Example for `PlayerClass`: a zombie, and a scout for the others.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /class     choose what you are in your next life
#   /zombie    admins become a zombie at once, and a human again

from cs16 import mod, PlayerClass


@mod.info(id="example_zombie_class", version="1.0.0",
          permissions=["entities", "messages", "commands"])
def _meta():
    pass


# The look of the zombie: the name of a folder in models/player. This one is in every
# Counter-Strike. If you have a zombie model, put its folder there and its name here. It must be
# made for players of Counter-Strike (it has 111 sequences): monsters of Half-Life do not work.
ZOMBIE_MODEL = "guerilla"

# What is left out is as in the game.
zombie = PlayerClass("Zombie", health=1500, speed=290, gravity=0.7, model=ZOMBIE_MODEL,
                     glow=(0, 255, 0), knife_damage=60, weapons=[], team="t", menu="/class")

scout = PlayerClass("Scout", health=80, speed=300, weapons=["scout", "deagle"], menu="/class")


@zombie.ability("Leap", key="use", cooldown=5)
def leap(player):
    # Forward and up. In the air it gives False, and then there is no need to wait 5 seconds.
    return player.leap(600, up=300)


@zombie.on_begin
def begin(player):
    player.chat("You are a zombie. Press E to leap.")


@mod.chat_command("/zombie")
def command(player, args):
    if not player.has_flag("h"):
        player.chat("This is only for admins")
    elif not zombie.take(player):
        zombie.give(player)
