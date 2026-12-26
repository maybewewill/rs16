# Example for `take_buttons`: a key gets a new meaning.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /dash      from now on the key "use" throws you forwards, every two seconds;
#              once more, and it opens doors again

import math
from cs16 import mod, Button, HookAction


@mod.info(id="example_buttons", version="1.0.0", permissions=["entities", "messages", "commands", "timers"])
def _meta():
    pass


ready = {}       # slot: when the next dash is possible


@mod.chat_command("/dash")
def dash(player, args):
    if ready.pop(player.slot, None) is None:
        ready[player.slot] = 0
        player.take_buttons(Button.USE)          # the game does not hear of it any more
    else:
        player.take_buttons(0)
    return HookAction.SUPERCEDE


@mod.timer(0.05)
def look():
    for player in mod.players(alive_only=True):
        held, pressed = player.taken_buttons()   # pressed: also when it was shorter than the timer
        if pressed & Button.USE and mod.time >= ready.get(player.slot, 0):
            ready[player.slot] = mod.time + 2
            yaw = math.radians(player.entity.v_angle[1])
            player.set_velocity((700 * math.cos(yaw), 700 * math.sin(yaw), 220))


@mod.hook("client_disconnect", phase="post")
def gone(ev):
    ready.pop(ev.slot, None)                     # the button is given back by itself
