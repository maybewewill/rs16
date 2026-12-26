# Commander: a player leads the bots of a team from above, as in a strategy game.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /commander        lead the bots of your team from above; once more, and the next round is yours
#   mouse and WASD    look around and fly, also through walls and roofs
#   left button       picks the bot under the crosshair; keep it down and sweep over more
#   right button      sends them there, or after the enemy there. A roof does not matter:
#                     they go to the room below it
#   use (e)           they stay where they are and keep watch
#   reload (r)        the menu: everybody, think for yourselves, buy
#
#   commander 1       who may: 0 nobody, 1 everybody, 2 admins with the flag "e"
#   commander_fog 1   the commander sees only the enemies that somebody of the team sees
#
# Every team can have a commander. Without one its bots play on their own.

import math
from cs16 import mod, vfx, Button, HookAction, Hud, Team

allowed = mod.register_cvar("commander", 1, "who may lead the bots with /commander: 0 nobody, 1 everybody, 2 admins", min=0, max=2)
fog = mod.register_cvar("commander_fog", 1, "1: a commander sees only the enemies the team sees", min=0, max=1)

MINE = "sprites/commander/mine.spr"      # a green ring
FOE = "sprites/commander/foe.spr"        # a red one
mod.precache_model(MINE)
mod.precache_model(FOE)

KEYS = Button.ATTACK | Button.ATTACK2 | Button.USE | Button.RELOAD
HEIGHT = 700             # so far above the team the commander begins
GREEN, RED = (60, 255, 90, 200), (255, 60, 40, 200)
RIFLE = {Team.T: "ak47", Team.CT: "m4a1"}

team = Hud("commander_team", x=0.8, y=0.33, color=(160, 220, 255), priority=8)

commanders = {}          # slot: Commander


class Commander:
    def __init__(self, player):
        self.player, self.team = player, player.team
        self.chosen = []         # the slots of the bots that listen
        self.known = {}          # slot of an enemy: until when it is seen
        self.turn = 0
        self.orders = []         # who is told in the next moments where to go
        friends = [p.origin for p in mod.players() if p.team == self.team and p.alive] or [player.origin]
        x, y, z = [sum(axis) / len(axis) for axis in zip(*friends)]
        # Behind them, with the view to the middle of the map: there is nothing to see outside of it.
        starts = [s.origin for s in mod.entities("info_player_start") + mod.entities("info_player_deathmatch")]
        a, b, c = [sum(axis) / len(axis) for axis in zip(*(starts or friends))]
        ahead = math.atan2(b - y, a - x)
        self.place = x - HEIGHT / 2 * math.cos(ahead), y - HEIGHT / 2 * math.sin(ahead), z + HEIGHT
        self.view = 60.0, math.degrees(ahead), 0.0
        player.take_buttons(KEYS)
        self.go_up()

    def go_up(self):
        self.player.observe(self.place, self.view)
        self.player.center_print("Left button picks, right button sends")   # in place of "Free Look"

    def bots(self):
        return [p for p in mod.players() if p.is_bot and p.alive and p.team == self.team]

    def picked(self):
        return [bot for bot in self.bots() if bot.slot in self.chosen]

    def foes(self):
        return [p for p in mod.players()
                if p.alive and p.team in (Team.T, Team.CT) and p.team != self.team]

    def choose(self, slots):
        for slot in self.chosen:
            if slot not in slots:
                ring(self.player, slot, None)
        for slot in slots:
            if slot not in self.chosen:
                ring(self.player, slot, MINE)
        self.chosen = slots
        self.turn = 5                            # the list is next

    def think(self):
        if self.player.alive:                    # a new round has begun
            self.go_up()
        self.place, self.view = self.player.origin, self.player.entity.v_angle
        view = forward(self.view)
        held, pressed = self.player.taken_buttons()
        if (held | pressed) & Button.ATTACK:
            bot = under_the_crosshair(self.place, view, self.bots())
            if pressed & Button.ATTACK:
                self.choose([bot.slot] if bot else [])
            elif bot and bot.slot not in self.chosen:
                self.choose(self.chosen + [bot.slot])
        if pressed & Button.ATTACK2:
            self.send(view)
        if self.orders:
            self.tell()
        if pressed & Button.USE:
            self.orders = []
            for bot in self.picked():
                bot.bot_hold()
        if pressed & Button.RELOAD:
            menu.show(self.player)

    def send(self, view):
        foe = under_the_crosshair(self.place, view, [p for p in self.foes() if self.sees(p)])
        self.orders = []
        if foe:
            for bot in self.picked():
                if bot.bot_attack(foe):
                    line(self.player, bot, foe.origin, RED)
            return
        bots = self.picked()
        for place in places(self.place, view):
            if any(go(bot, 0, place) for bot in bots[:3]):
                self.orders = [(bot.slot, number, place) for number, bot in enumerate(bots)]
                return vfx.shockwave_ring(place, 90.0, GREEN, slot=self.player)
        self.player.center_print("Nobody can go there.")

    def tell(self):
        """Three at a time: to find a way takes the server a while."""
        now, self.orders = self.orders[:3], self.orders[3:]
        for bot in self.bots():
            for slot, number, place in now:
                if slot == bot.slot and go(bot, number, place):
                    line(self.player, bot, place, GREEN)

    def sees(self, foe):
        return not fog.bool or mod.time < self.known.get(foe.slot, 0)

    def look(self):
        """Every time a part of all there is to do, so that no frame of the server takes long."""
        self.turn = (self.turn + 1) % 7
        if self.turn == 5:
            self.choose([bot.slot for bot in self.picked()])      # without the dead
            for slot in self.chosen:
                ring(self.player, slot, MINE)
        elif self.turn == 6:
            self.show()
        else:
            self.watch(self.foes()[self.turn::5])

    def watch(self, foes):
        """Who of the team sees these enemies. The commander is not even sent the others."""
        eyes = [eye(p) for p in mod.players() if p.team == self.team and p.alive]
        lines = [(start, eye(foe)) for foe in foes for start in eyes] if fog.bool else []
        free = [trace.fraction == 1.0 for trace in mod.trace_lines(lines, ignore=1)]
        for i, foe in enumerate(foes):
            if any(free[i * len(eyes):(i + 1) * len(eyes)]):
                self.known[foe.slot] = mod.time + 1.5
            self.player.set_sees(foe, self.sees(foe))
            if self.sees(foe):
                ring(self.player, foe.slot, FOE)

    def show(self):
        rows = [f"{'>' if bot.slot in self.chosen else '  '} {bot.name[:14]}  {bot.health:.0f}  {bot.bot_task}"
                for bot in self.bots()]
        team.show(self.player, "\n".join(rows[:12]) or "nobody is left")


# --- the way in and out -------------------------------------------------------------------------

@mod.chat_command("/commander")
def commander(player, words):
    if player.slot in commanders:
        leave(player)
        player.chat("You play again from the next round on.")
    elif not allowed.int or allowed.int == 2 and not player.has_flag("e"):
        player.chat("You cannot be a commander on this server.")
    elif player.team not in (Team.T, Team.CT):
        player.chat("Join a team first: you will lead its bots.")
    elif any(c.team == player.team for c in commanders.values()):
        player.chat("Your team has a commander.")
    else:
        commanders[player.slot] = Commander(player)
        menu.show(player)
    return HookAction.SUPERCEDE


def leave(player):
    c = commanders.pop(player.slot)
    c.choose([])
    for other in mod.players():
        if other.slot != player.slot:
            player.set_sees(other, True)
    player.take_buttons(0)
    if not player.alive:
        player.observe(player.origin, player.entity.v_angle, keys=True)    # like all the dead
    team.clear(player)
    dismiss(c)


def dismiss(c):
    for bot in c.bots():
        bot.bot_free()


@mod.hook("client_disconnect", phase="post")
def gone(ev):
    c = commanders.pop(ev.slot, None)
    if c:
        dismiss(c)


@mod.hook("server_activate", phase="post")
def new_map(ev):
    commanders.clear()


# --- the menu -----------------------------------------------------------------------------------

def on_menu(player, item, info):
    c = commanders.get(player.slot)
    if c is None:
        return
    if info == "all":
        c.choose([bot.slot for bot in c.bots()])
    elif info == "free":
        c.orders = []
        for bot in c.picked():
            bot.bot_free()
    elif info:
        for bot in c.picked():
            for thing in info.split():
                bot.bot_buy(RIFLE[c.team] if thing == "rifle" else thing)
    menu.show(player)


menu = mod.menu("Commander", on_menu, allow_exit=False)
menu.add_item("Everybody", "all")
menu.add_item("Think for yourselves", "free")
menu.add_item("Buy rifles and armor", "rifle vesthelm")
menu.add_item("Buy sniper rifles", "awp")
menu.add_item("Buy grenades", "hegren flash")


# --- on the clock -------------------------------------------------------------------------------

@mod.timer(0.05)
def think():
    for c in list(commanders.values()):
        if c.player.team == c.team:
            c.think()
            c.look()
        else:                                    # they went to the other team
            leave(c.player)


# --- small things -------------------------------------------------------------------------------

def forward(angles):
    pitch, yaw = math.radians(angles[0]), math.radians(angles[1])
    return (math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), -math.sin(pitch))


def eye(player):
    x, y, z = player.origin
    return (x, y, z + 17)


def places(start, view):
    """What is under the crosshair, and what is below that: a roof hides a room.
    A line that begins in a wall or outside of the map ends there, so many begin along the view."""
    end = tuple(s + v * 8192 for s, v in zip(start, view))
    lines = [(tuple(s + v * far for s, v in zip(start, view)), end) for far in range(0, 8192, 48)]
    found = []
    for trace in mod.trace_lines(lines, ignore=1):
        place = tuple(e - v * 4 for e, v in zip(trace.end, view))
        if trace.fraction < 1.0 and not trace.start_solid and (not found or math.dist(place, found[-1]) > 8):
            found.append(place)
    return found


def under_the_crosshair(start, view, players):
    """The player nearest to the line of the view, if one is near enough."""
    best, nearest = None, 1.0
    for p in players:
        to = [a - b for a, b in zip(p.origin, start)]
        along = sum(a * b for a, b in zip(to, view))
        aside = math.dist(to, [v * along for v in view])
        miss = aside / (40 + along * 0.03)       # 1.0 is the edge of what counts as a hit
        if along > 0 and miss < nearest:
            best, nearest = p, miss
    return best


def go(bot, number, place):
    """Bots that go to the same place stand beside each other."""
    x, y, z = place
    turn = number * 2.4                          # a spiral, like the seeds of a sunflower
    far = 48 * math.sqrt(number)
    beside = (x + far * math.cos(turn), y + far * math.sin(turn), z)
    return bot.bot_go(beside) or bot.bot_go(place)


def ring(player, slot, sprite):
    """A ring that goes with a player for a second; only one client sees it."""
    mod.send_message("temp_entity", [125, slot + 1], to=player, reliable=False)
    if sprite:
        mod.send_message("temp_entity", [124, slot + 1, 0.0, sprite, 10], to=player, reliable=False)


def line(player, bot, end, color):
    vfx.laser_beam(bot.origin, end, color, life=6, width=12, slot=player)
