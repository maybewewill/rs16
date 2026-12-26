# Rewind: the round runs backwards for everybody, and the dead see again how they died.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /rewind 6           six seconds go back: players, grenades, the bomb, doors, money, score and
#                       clock. Then the game goes on from there. For admins with the flag "e";
#                       in a console it is `rewind 6`.
#   /rewind stop        the game goes on from what is on the screen now
#   rewind_speed 2      seconds of the game per second on the way back, 0.1 to 8
#   rewind_on_death 1   the dead see their last four seconds through the eyes of their killer

from cs16 import mod, HookAction, Rewind, Scheduler


@mod.info(id="rewind", name="Rewind", version="1.0.0",
          permissions=["entities", "messages", "commands", "timers", "sound", "hud", "cvars", "admins"])
def _meta():
    pass


past = Rewind(seconds=30)
tasks = Scheduler()

speed = mod.register_cvar("rewind_speed", 2, "seconds of the game per second on the way back", min=0.1, max=8)
on_death = mod.register_cvar("rewind_on_death", 0, "1: the dead see how they died, through the eyes of their killer", min=0, max=1)

FADE_OUT = 1             # the color comes and stays, instead of going
BLUE = (30, 90, 255, 30)
REPLAY = 4.0             # so many seconds of the past a dead player sees
WAIT = 1.0               # so long after the death
AFTER_DEATH = 0.5        # and so long the replay goes on when the killer has shot

mod.precache_sound("ambience/port_suckin1.wav")
mod.precache_sound("debris/beamstart8.wav")

watching = {}            # who watches: the name of the killer


@mod.chat_command("/rewind")
def in_the_chat(player, words):
    player.chat(rewind(player, words))
    return HookAction.SUPERCEDE


@mod.console_command("rewind")
def on_the_console(player, words):
    return rewind(player, " ".join(words))


def rewind(player, words):
    if player is not None and not player.has_flag("e"):   # None is the console of the server
        return "Only an admin can turn back time."
    if words == "stop":
        return "The game goes on." if past.stop() else "The time runs forwards."
    try:
        seconds = float(words or 6)
    except ValueError:
        return "How many seconds? /rewind 6"
    if not 0 < seconds <= 60:
        return "From 1 to 60 seconds."
    going = past.back(seconds, speed.float)
    if going is None:
        return "There is nothing to go back to."
    watching.clear()
    mod.screen_fade(0.2, going / speed.float + 1, FADE_OUT, BLUE)
    everybody_hears("ambience/port_suckin1.wav", pitch=70)
    return f"{going:.1f} seconds back."


@mod.hook("rewound", phase="post")
def there(ev):
    """The game goes on from here."""
    mod.screen_fade(0.5, 0.0, 0, BLUE)
    everybody_hears("debris/beamstart8.wav", pitch=130)


@mod.hook("player_killed", phase="post")
def after_a_death(ev):
    killer = ev.killer
    if killer is None or killer == ev.victim or not on_death.bool:
        return
    slot, name = killer.slot, killer.name
    tasks.after(WAIT, lambda dead: replay(dead, slot, name), player=ev.victim)


def replay(dead, slot, name):
    killer = mod.player(slot)
    if killer is not None and killer.name == name and not dead.alive:
        if past.watch(dead, killer, REPLAY, ago=WAIT + REPLAY - AFTER_DEATH):
            watching[dead.slot] = name


@mod.timer(0.1)
def show():
    left = past.left()
    if left is not None:
        write(f"<<  {left:.1f}")
    for slot, name in list(watching.items()):
        dead = mod.player(slot)
        if dead is not None and past.watching(dead) is not None:
            write(f"THROUGH THE EYES OF {name}\nfire or jump: back to the game", dead)
        else:
            del watching[slot]


def write(text, player=None):
    mod.hud(text, y=0.22, slot=player, channel=4, rgba=(120, 180, 255, 255),
            fadein=0.0, hold=0.25, fadeout=0.1)


def everybody_hears(sound, pitch):
    for player in mod.players():
        if not player.is_bot:
            player.emit_sound(sound, pitch=pitch)
