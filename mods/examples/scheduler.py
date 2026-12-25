# Example for `Scheduler`: functions that run later.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   Everybody who joins is greeted after ten seconds.
#   An admin writes /restartin 30 in the chat: the round starts anew in 30 seconds.
#   /restartin 0 calls it off.

from cs16 import mod, HookAction, Scheduler


@mod.info(id="example_scheduler", version="1.0.0", permissions=["timers", "messages", "commands", "admins", "cvars"])
def _meta():
    pass


tasks = Scheduler()
seconds_left = 0


def greet(player):
    player.chat(f"Welcome, {player.name}! Write /rs to reset your score.")


@mod.hook("client_put_in_server", phase="post")
def on_join(ev):
    # `player=` gives the player to the function. When they leave before, nothing happens.
    tasks.after(10, greet, player=ev.player)


# Every two minutes, as long as the server runs.
@tasks.every(120)
def tip():
    mod.print_all("Tip: /restartin 30 starts the round anew (admins).")


def count_down():
    global seconds_left
    seconds_left -= 1
    if seconds_left > 0:
        mod.center_print(f"Restart in {seconds_left}")
    else:
        mod.set_cvar("sv_restart", "1")


@mod.chat_command("/restartin")
def restart_in(player, args):
    global seconds_left
    if player.has_flag("c") and args.strip().isdigit():
        seconds_left = int(args)
        # A task with a name takes the place of the one that had it: no two count at once.
        if seconds_left == 0:
            tasks.cancel("restart")
        else:
            tasks.every(1, count_down, times=seconds_left, name="restart")
    return HookAction.SUPERCEDE
