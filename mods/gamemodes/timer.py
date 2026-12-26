# The clock for maps where everybody goes alone against time: kz_, bhop_, surf_, deathrun_.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /start          back to where the clock starts; the run is over
#   /cp /tp         keep this place, go back to it; /prevcp goes to the one before
#   /stop           the run is over
#   /top            the best ten of this map, without and with /tp
#   /best           your own best times
#   /clock          the clock on the screen, on and off
#
# cp, tp, prevcp and start work in the console, too: bind mouse4 cp
#
# Where a run starts and ends the map says or you say:
#   - a button of the map with one of the names below starts or ends it;
#   - or boxes with the names kz_start and kz_end, made in the game with /edit (mods/tools/edit.py)
#     or by hand in configs/places/<map>.toml. The run starts when a player leaves kz_start.
#   - boxes kz_stop_1, kz_stop_2 ... on the way must be touched in this order. They show the time
#     up to there, and nobody can leave out a part of the way.
#
# The server keeps the best times. Times made with other values of gravity or of the movement in
# the air are kept apart, so that they are never compared with each other.

import json

from cs16 import mod, HookAction, Hud, PlayerData, Scheduler, Zone


@mod.info(id="timer", name="Clock for runs", version="1.0.0",
          description="Start, end, checkpoints and best times on kz, bhop, surf and deathrun maps",
          permissions=["entities", "messages", "commands", "timers", "storage", "cvars"])
def _meta():
    pass


# ---- Settings ----

CHECKPOINTS = True      # False: no /cp and /tp
MOST_STOPS = 16         # kz_stop_1 to kz_stop_16
MOST_CHECKPOINTS = 64   # for each player

# What the makers of maps call the button that starts the clock, or what it sets off.
START_NAMES = ["counter_start", "counter_start_button", "clockstart", "clockstartbutton",
               "firsttimerelay", "but_start", "multi_start", "timer_startbutton",
               "start_timer_emi", "gogogo"]
STOP_NAMES = ["counter_off", "counter_stop_button", "clockstop", "clockstopbutton", "but_stop",
              "multi_stop", "stop_counter", "m_counter_end_emi", "timer_stopbutton"]

# Whoever changes one of these makes another game of it.
RULES = ["sv_gravity", "sv_airaccelerate", "sv_accelerate", "sv_friction", "sv_stopspeed",
         "sv_maxspeed", "sv_stepsize", "edgefriction"]

DUCKING = 1 << 14

settings = PlayerData(clock=True)
tasks = Scheduler()
# Below the bar of spectators, beside the radar.
clock = Hud("clock", x=-1, y=0.12, color=(255, 200, 80), priority=2)
watchers = Hud("watchers", x=0.8, y=0.25, color=(200, 200, 200))


class Run:
    """What one player is doing."""

    def __init__(self):
        self.began = None       # when; None while no clock runs
        self.rules = ""
        self.stops = []         # the time at each kz_stop
        self.home = None        # where /start leads
        self.forget()

    def forget(self):
        self.places = []        # of /cp
        self.kept = 0
        self.used = 0


runs = {}                       # slot -> Run
stops_here = 0                  # how many kz_stop this map has


def run_of(player):
    if player.slot not in runs:
        runs[player.slot] = Run()
    return runs[player.slot]


def text_of(seconds):
    thousandths = int(round(seconds * 1000))
    return f"{thousandths // 60000:02d}:{thousandths // 1000 % 60:02d}.{thousandths % 1000:03d}"


def rules():
    """The values of the movement that are not those of the original."""
    changed = []
    for name in RULES:
        cvar = mod.get_cvar(name)
        if cvar and cvar.float != float(cvar.default):
            changed.append(f"{name} {cvar.value}")
    return ", ".join(changed)


def table(rules, helped):
    return f"timer {mod.map_name} {'tp' if helped else 'pro'} {rules}".strip()


def key_of(player):
    """Who has no id, on a LAN or at the machine of the server, is known by name."""
    return player.steamid if settings.saved(player) else f"name {player.name}"


# ---- The run ----

def begin(player, when):
    run = run_of(player)
    if player.is_bot or player.noclip:
        return
    run.began = when
    run.rules = rules()
    run.stops = []
    run.forget()                # a checkpoint near the end would win every run


def give_up(player, why=None):
    run = run_of(player)
    if run.began is not None:
        run.began = None
        clock.clear(player)
        if why:
            player.chat(f"The clock stops: {why}")


def finish(player, when):
    run = run_of(player)
    if run.began is None:
        return
    if len(run.stops) < stops_here:
        player.chat(f"You have left out a part of the way: kz_stop_{len(run.stops) + 1}")
        return
    seconds = round(when - run.began, 3)
    run.began = None
    if seconds < 0.1:           # put from the start right into the end
        return
    clock.show(player, f"{text_of(seconds)}", seconds=5)
    if run.rules != rules():
        player.chat(f"{text_of(seconds)}. It does not count: the rules changed on the way")
        return
    helped = run.used > 0
    name, key = table(run.rules, helped), key_of(player)
    old = mod.leaderboard.rank(name, key)
    gained = ""
    if old:
        change = seconds + old["score"]
        gained = f", {abs(change):.3f} s {'faster' if change < 0 else 'slower'} than your best"
    if not old or seconds < -old["score"]:
        # The first is the one with the highest score.
        note = {"name": player.name, "cp": run.kept, "tp": run.used}
        mod.leaderboard.upsert(name, key, -seconds, json.dumps(note))
    now = mod.leaderboard.rank(name, key)
    way = f"{run.used} times /tp" if helped else "without /tp"
    mod.chat_all(f"{player.name}: {text_of(seconds)} {way}, "
                 f"place {now['rank']} of {now['total']}{gained}")


# ---- Where it starts and ends ----

start = Zone("kz_start")
end = Zone("kz_end")


@start.on_enter
def in_start(player):
    if not player.is_bot:
        give_up(player)


@start.on_inside(every=0.5)
def wait_in_start(player):
    if player.on_ground and not player.is_bot:
        run_of(player).home = place_of(player)


@start.on_leave
def out_of_start(player):
    if player.alive:
        begin(player, start.time())


@end.on_enter
def in_end(player):
    if not player.is_bot:
        finish(player, end.time())


def add_stop(number):
    stop = Zone(f"kz_stop_{number}")

    @stop.on_enter
    def passed(player):
        run = run_of(player)
        if run.began is None or len(run.stops) >= number:
            return
        if len(run.stops) < number - 1:
            player.chat(f"You have left out a part of the way: kz_stop_{len(run.stops) + 1}")
            return
        run.stops.append(stop.time() - run.began)
        player.chat(f"{number} of {stops_here}: {text_of(run.stops[-1])}")


for number in range(1, MOST_STOPS + 1):
    add_stop(number)


def count_stops():
    """The numbers from 1 on without a gap: one behind a gap could never be reached."""
    global stops_here
    names = {place.name for place in mod.places(kind="box")}
    stops_here = 0
    while stops_here < MOST_STOPS and f"kz_stop_{stops_here + 1}" in names:
        stops_here += 1


@mod.hook("entity_use", phase="post")
def used(ev):
    if ev.activator is None or not 1 <= ev.activator.index <= mod.max_clients:
        return
    names = [ev.entity.targetname.lower()]
    if ev.classname in ("func_button", "func_rot_button"):
        names.append(ev.entity.target.lower())
    player = mod.player(ev.activator.index - 1)
    if player is None or player.is_bot or not player.alive:
        return
    if any(name in START_NAMES for name in names):
        begin(player, mod.time)
        run_of(player).home = place_of(player)
    elif any(name in STOP_NAMES for name in names):
        finish(player, mod.time)


@mod.hook("server_activate", phase="post")
def new_map(ev):
    runs.clear()
    count_stops()
    # The one of sv_kz_mode forgets its times, and its checkpoints would lead past this clock.
    mod.set_cvar("sv_kz_timer", 0)


@mod.hook("player_spawn", phase="post")
def spawned(ev):
    if ev.player.is_bot:
        return
    give_up(ev.player, "a new life")
    run = run_of(ev.player)
    if run.home is None:
        run.home = place_of(ev.player)


@mod.hook("player_killed", phase="post")
def killed(ev):
    if not ev.victim.is_bot:
        give_up(ev.victim, "you are dead")


@mod.hook("client_disconnect", phase="post")
def left(ev):
    runs.pop(ev.slot, None)


# ---- Checkpoints ----

def place_of(player):
    return player.origin, player.view_angles, bool(player.flags & DUCKING)


def put(player, place):
    origin, angles, ducked = place
    body = player.entity
    if ducked:                  # there may be no room to stand
        body.flags = body.flags | DUCKING
        body.set_size((-16, -16, -18), (16, 16, 32))
    player.set_origin(origin)
    player.set_velocity((0, 0, 0))
    body.basevelocity = (0, 0, 0)
    player.set_angles(angles)


def may(player):
    if not CHECKPOINTS:
        player.chat("There are no checkpoints on this server")
    elif not player.alive:
        player.chat("Only for the living")
    else:
        return True
    return False


@mod.chat_command("/cp", description="keeps the place where you stand")
def keep(player, args):
    if not may(player):
        return
    if not player.on_ground or player.noclip:
        player.chat("Stand on the ground first")
        return
    run = run_of(player)
    run.places.append(place_of(player))
    run.places = run.places[-MOST_CHECKPOINTS:]
    run.kept += 1
    player.chat(f"Checkpoint {run.kept}")


@mod.chat_command("/tp", "/gocheck", description="goes to the last checkpoint")
def back(player, args):
    run = run_of(player)
    if not may(player):
        return
    if not run.places:
        player.chat("There is no checkpoint: /cp makes one")
        return
    run.used += 1
    put(player, run.places[-1])


@mod.chat_command("/prevcp", "/stuck", description="goes to the checkpoint before the last one")
def further_back(player, args):
    run = run_of(player)
    if may(player) and len(run.places) > 1:
        run.places.pop()
    back(player, args)


@mod.chat_command("/start", "/reset", description="goes to where the clock starts")
def to_start(player, args):
    run = run_of(player)
    if not player.alive or run.home is None:
        return
    give_up(player)
    run.forget()
    put(player, run.home)


@mod.chat_command("/stop", description="ends your run")
def stop_run(player, args):
    give_up(player, "you wanted it")


def typed(word, func):
    @mod.console_command(word)
    def command(player, words):
        if player is not None:
            func(player, "")
        return HookAction.HANDLED


for word, func in (("cp", keep), ("tp", back), ("gocheck", back), ("prevcp", further_back),
                   ("stuck", further_back), ("start", to_start), ("reset", to_start)):
    typed(word, func)


# ---- Times ----

@mod.chat_command("/top", description="the best times of this map")
def top(player, args):
    now = rules()
    for helped, title in ((False, "without /tp"), (True, "with /tp")):
        rows = mod.leaderboard.top(table(now, helped), limit=5)
        if rows:
            player.chat(f"The best {title}:")
        for row in rows:
            note = json.loads(row["payload"])
            more = f", {note['tp']} times /tp" if helped else ""
            player.chat(f"{row['rank']}. {text_of(-row['score'])} {note['name']}{more}")
    if not any(mod.leaderboard.count(table(now, helped)) for helped in (False, True)):
        player.chat("Nobody has reached the end yet")


@mod.chat_command("/best", description="your own best times")
def best(player, args):
    now, any_time = rules(), False
    for helped, title in ((False, "without /tp"), (True, "with /tp")):
        row = mod.leaderboard.rank(table(now, helped), key_of(player))
        if row:
            any_time = True
            player.chat(f"{text_of(-row['score'])} {title}, place {row['rank']} of {row['total']}")
    if not any_time:
        player.chat("You have not reached the end yet")


# ---- On the screen ----

@mod.chat_command("/clock", description="shows or hides the clock")
def switch_clock(player, args):
    settings[player].clock = not settings[player].clock
    clock.clear(player)
    player.chat(f"The clock is {'on' if settings[player].clock else 'off'}")


@tasks.every(0.25)
def show():
    looks_at = {}               # slot of the one who is watched -> that player and the names
    for player in mod.players():
        if player.is_bot:
            continue
        seen = player
        if not player.alive:
            body = player.entity
            seen = mod.player(body.iuser2 - 1) if body.iuser1 in (1, 2, 4) and body.iuser2 else None
            if seen is None:
                continue
            looks_at.setdefault(seen.slot, (seen, []))[1].append(player.name)
        run = runs.get(seen.slot)
        if run is None or run.began is None:
            continue
        if seen.noclip:
            give_up(seen, "noclip")
        elif settings[player].clock:
            seconds = int(mod.time - run.began)
            line = f"{seconds // 60:02d}:{seconds % 60:02d}"
            if run.kept or run.used:
                line += f"   {run.kept} /cp   {run.used} /tp"
            clock.show(player, line, seconds=1)
    for seen, names in looks_at.values():
        if seen.is_bot:
            continue
        more = f"\n+{len(names) - 8}" if len(names) > 8 else ""
        watchers.show(seen, "Watching you:\n" + "\n".join(names[:8]) + more, seconds=1)


@tasks.every(5)
def look_for_new_boxes():
    count_stops()               # an admin may be making them
