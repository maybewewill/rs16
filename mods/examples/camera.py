# Example for `Camera`: a flight around the player.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /look      your view flies once around you; again: you have your own eyes back

from math import cos, pi, sin

from cs16 import mod, Camera


@mod.info(id="example_camera", version="1.0.0", permissions=["entities", "messages", "commands"])
def _meta():
    pass


camera = Camera()


@mod.chat_command("/look")
def look(player, args):
    if camera.stop(player):
        return
    x, y, z = player.origin
    circle = [(x + 200 * cos(n * pi / 4), y + 200 * sin(n * pi / 4), z + 80) for n in range(9)]
    # It looks at the player all the time, wherever they go.
    camera.fly(player, circle, seconds=8, look_at=player.entity)


@camera.on_end
def end(player):
    player.chat("You have your own eyes again")
