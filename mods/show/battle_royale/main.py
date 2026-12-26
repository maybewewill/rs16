# Battle royale: a plane drops everybody with nothing but a knife. Weapons lie on the ground, crates
# come down, a ring of light closes in, and who is left last has won.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   battle_royale 1     from the next round on, on any map; 0 ends it with the round
#   battle_now          the same at once; for the console of the server and admins (flag "e")
#   battle_time 210     so many seconds until the ring is closed
#   battle_wait 0       so many seconds the ring stands still before it moves; 0 is a part of the time
#   battle_loot 70      so many weapons lie on the ground
#   battle_crates 1     a plane drops a crate whenever the ring moves
#   /wins               who of the players has won how often
#
# Look where you want to fly to. When only one team is left it is split in two, until one player is
# left: so bots fight to the end as well.

import math
import random
from cs16 import mod, vfx, Camera, HookAction, Hud, PlayerData, Prop, Scheduler, Team, WeaponId, Zone

wanted = mod.register_cvar("battle_royale", 0, "1: battle royale from the next round on", min=0, max=1)
length = mod.register_cvar("battle_time", 210, "seconds until the ring is closed", min=15, max=500)
pause = mod.register_cvar("battle_wait", 0, "seconds the ring stands still before it moves, 0: a part of battle_time", min=0, max=120)
weapons = mod.register_cvar("battle_loot", 70, "so many weapons lie on the ground", min=0, max=150)
crates = mod.register_cvar("battle_crates", 1, "1: a plane drops a crate whenever the ring moves", min=0, max=1)

# What lies about: the number of the item in a map, how often, and the color of its light.
WHITE, GREEN, BLUE, GOLD = (255, 255, 255), (60, 255, 90), (70, 130, 255), (255, 190, 40)
OFTEN = [(0, 3, GREEN), (1, 3, GREEN), (3, 3, GREEN), (2, 2, GREEN), (12, 3, GREEN), (13, 2, GREEN),
         (4, 3, BLUE), (6, 3, BLUE), (5, 2, BLUE), (8, 3, BLUE), (10, 1, GOLD), (11, 1, GOLD),
         (15, 5, WHITE), (14, 3, WHITE), (16, 4, WHITE), (17, 3, WHITE)]
LOOT = [(item, color) for item, often, color in OFTEN for n in range(often)]

# The ring waits, then it shrinks to this part of its first size; parts of the whole time.
STAGES = [(0.20, 0.15, 0.55), (0.10, 0.15, 0.28), (0.08, 0.12, 0.10), (0.05, 0.15, 0.0)]
BEAMS, ORANGE = 28, (255, 120, 20)
PLANE = 350                       # units per second, but it flies for six seconds at least
FLY, FLIGHT = 380, 9              # who has jumped flies so fast, for so many seconds at most
SINK, DROP = 45, 170              # and comes down so fast, players at least and bots; faster for who looks down
ENOUGH = 500                      # spots, on a huge map
SHORT, ROOM = 400, 0.5            # shorter ways of a plane look silly, and so does a camera that is nearer
WALK = 160                        # one step of the search goes so far
FALLING = 1 << 5                  # the kind of damage
ON_GROUND, UNSEEN, CROUCHED = 1 << 9, 1 << 7, 1 << 14       # flags; bots do not attack who is unseen
HORN = "ambience/rd_shipshorn.wav"
LIGHT = "sprites/laserbeam.spr"
mod.precache_sound(HORN)
mod.precache_model(LIGHT)

zone = Zone("ring")
plane = Prop("models/osprey.mdl", size=(1200, 1200, 200), animation="rotor")
crate = Prop("models/w_weaponbox.mdl", falls=True)
data = PlayerData("battle_royale", wins=0)
top = Hud("battle_top", y=0.08, color=(255, 200, 90), priority=5)
news = Hud("battle_news", y=0.28, color=(255, 255, 255), priority=6)
camera = Camera("battle")
tasks = Scheduler()
land = battle = None
chores = []                       # what `do_a_chore` does next


class Land:
    """What a battle has to know of a map. It is found when the map begins, in about a thousand short steps."""

    def __init__(self, spacing=160):
        self.starts = mod.entities("info_player_start") + mod.entities("info_player_deathmatch")
        self.spacing = spacing                    # so far are the spots from each other
        self.known, self.edge = {}, []            # how short a walk it is to where the search has been
        self.spots, self.found = [], {}           # where one can walk to
        self.air, self.sink = 0, SINK             # how high the air is, and how fast players come down
        self.skies, self.above = [], []           # places to jump from: a spot, and how far above it there is nothing
        self.ways, self.maybe = [], []            # for the plane with the players
        self.steps = [self.next_start]

    def next_start(self):
        """The largest area with a place where players begin, so there is a way between all of its spots."""
        self.spots = max(self.spots, list(self.found.values()), key=len)
        self.found, self.steps = {}, [self.next_start]
        if self.starts and len(self.spots) < ENOUGH:
            start = self.starts.pop().origin
            start = mod.stand_spot(start, 500) or start
            if not any(near in self.known for near in self.around(start, 64, 48)):
                self.edge, self.steps = [start], [self.walk]
        elif len(self.spots) <= 60 and self.spacing > 48:
            self.__init__(48)                     # a small map
        else:
            some = random.sample(self.spots, min(len(self.spots), 300))
            self.steps = [lambda spot=spot: self.look_up(spot) for spot in some] + [self.find_skies]

    def walk(self):
        """All places a short walk away from one at the edge of what is known."""
        self.steps = [self.walk]
        for n in range(200):                      # most of them are known by now
            if not self.edge or len(self.found) >= ENOUGH:
                self.steps = [self.next_start]
                return
            x, y, z = place = self.edge.pop(0)
            if self.known.get(self.square(place, 64, 48), WALK) > WALK * 0.6:
                break
        else:
            return
        for spot in mod.walk_area((x - 8, y - 8, z - 20), (x + 8, y + 8, z + 20), WALK, spacing=48):
            place, far = spot["origin"], spot["distance"]
            square = self.square(place, 64, 48)
            before = self.known.get(square)
            if before is None or far < before:
                self.known[square] = far
            if before is None:
                self.keep(place)
                if far > WALK * 0.6:
                    self.edge.append(place)

    def square(self, place, wide, high):
        x, y, z = place
        return (round(x / wide) * 1024 + round(y / wide)) * 1024 + round(z / high)

    def around(self, place, wide, high):
        square = self.square(place, wide, high)
        return [square + a * 1024 * 1024 + b * 1024 + c for a in (-1, 0, 1) for b in (-1, 0, 1) for c in (-1, 0, 1)]

    def keep(self, place):
        """If no other spot is near, and if it is not in a lift or in a box: `walk_area` goes through both."""
        square = self.square(place, self.spacing, 100)
        if square not in self.found:
            x, y, z = place
            near = [self.found[other] for other in self.around(place, self.spacing, 100) if other in self.found]
            if all(math.dist(place, spot) > self.spacing * 0.8 for spot in near) and is_free(place, (x, y, z + 1)):
                self.found[square] = place

    def look_up(self, spot):
        self.above.append((spot, self.height(spot)))

    def find_skies(self):
        self.known = {}                                                        # it takes memory
        self.air = max([up for spot, up in self.above] + [0])
        self.sink = max(SINK, self.air / FLIGHT)
        self.skies = [(spot, up) for spot, up in self.above if up > max(150, self.air * 0.6)]
        self.steps = [lambda n=n: self.find_ways(self.skies[n:n + 30]) for n in range(0, len(self.skies), 30)]

    def find_ways(self, skies):
        if len(self.ways) < 3:
            self.maybe = []
            looks = [lambda sky=sky: self.maybe.extend(ways_over(*sky)) for sky in skies]
            self.steps = looks + [self.try_ways] + self.steps

    def try_ways(self):
        longest = sorted(self.maybe, key=lambda way: -way.length)[:24]
        self.steps = [lambda way=way: self.try_way(way) for way in longest] + self.steps

    def try_way(self, way):
        way.back, free = 0, []
        sides = [lambda far=far: free.append(way.free(far)) for far in (-3500, 3500)]
        self.steps = sides + [lambda: self.look_at(way, free)] + self.steps

    def look_at(self, way, free):
        if way.make_room(free):
            places = [(back, aside) for back in (-420, 420) for aside in (520, -520)]
            looks = [lambda place=place: way.look_from(*place) for place in places]
            self.steps = looks + [lambda: self.ways.append(way)] + self.steps

    def height(self, spot):
        x, y, z = spot
        free = mod.trace_hull(spot, (x, y, z + 1800), 1, ignore=1)
        up = 0 if free.start_solid else free.fraction * 1800
        up = min(up, how_far_open([(x, y, z + 20 * n) for n in range(int(up / 20) + 3)]) * 20 - 60)
        return max(up - 230, min(up - 10, 270))              # with room for the plane


def how_far_open(places):
    """How many of them come before the first in the sky. On some maps a player has room there, too."""
    for n, what in enumerate(mod.contents_at(places)):
        if what in (-2, -6):                                 # solid, sky
            return n
    return len(places)


def is_air(places):
    return all(what == -1 for what in mod.contents_at(places))


def is_free(start, end):
    """Has a player room all the way?"""
    trace = mod.trace_hull(start, end, 1, ignore=1)
    return trace.fraction == 1.0 and not trace.start_solid


def is_empty(at, player):
    """Is nobody else there?"""
    return not mod.trace_hull(at, at, 1, skip=player).start_solid


class Ring:
    """It stands still, moves to a place inside of itself, stands still..."""

    def __init__(self, seconds):
        self.seconds, self.stage, self.moving = seconds, 0, False
        self.center = random.choice(land.spots)
        self.radius = self.first = max(math.dist(self.center, spot) for spot in land.spots) + 200
        self.goals = [self.center]                           # where bots go when they have to
        self.place = zone.add_round(self.center, self.radius)
        self.beams = []
        self.next(STAGES[0][0], pause.float)

    def next(self, part, seconds=0):
        self.until = mod.time + (seconds or part * self.seconds)

    def now(self):
        number, middle, radius = zone.places()[0]
        return middle, radius

    def light_up(self):
        """Two more beams."""
        self.beams += beams(2, ORANGE)
        self.stand(len(self.beams) - 2, 1)

    def stand(self, first, step):
        """These beams go to where the edge is now. A beam reaches from its origin to its angles."""
        (x, y, z), radius = self.now()
        rows = []
        for i in range(first, len(self.beams), step):
            turn = 2 * math.pi * i / BEAMS
            a, b = x + radius * math.cos(turn), y + radius * math.sin(turn)
            rows.append((self.beams[i], (a, b, z - 400), (a, b, z + 1500)))
        mod.set_entities(["origin", "angles"], rows)

    def go_on(self):
        """It begins to move, or to stand still."""
        if self.moving:
            self.stage, self.moving = self.stage + 1, False
            if self.stage < len(STAGES):
                self.next(STAGES[self.stage][0], pause.float)
            return
        wait, takes, part = STAGES[self.stage]
        old, self.radius = self.radius, self.first * part
        some = random.sample(land.spots, min(len(land.spots), 120))
        inside = [spot for spot in some if math.dist(spot, self.center) < old - self.radius]
        self.center = random.choice(inside or [self.center])
        self.goals = [spot for spot in some if math.dist(spot, self.center) < self.radius * 0.7] or [self.center]
        zone.resize(self.place, self.radius, seconds=takes * self.seconds, center=self.center)
        self.moving = True
        self.next(takes)
        battle.steps += [blow_the_horn, call_a_crate]


def blow_the_horn():
    news.show(None, "The ring closes in!", 4)
    for player in mod.players()[:1]:
        mod.emit_sound(player, HORN, attenuation=0)          # heard everywhere


class Way:
    """A straight way for a plane over a spot. The players hang below it, in rows of four, 350 units long."""

    def __init__(self, spot, up, yaw):
        x, y, z = spot
        self.spot, self.over, self.yaw = spot, (x, y, z + up), yaw
        self.ahead = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
        self.back = 0                                         # how far behind the spot it starts
        ends = [(self.over, self.at(far, 0)) for far in (-3500, 3500)]
        self.back, ahead = [line.fraction * 3450 for line in mod.trace_lines(ends, ignore=1)]
        self.length = self.back + ahead - 100

    def make_room(self, free):
        """Shorter, so that eight rows of players have room all the way."""
        self.back, ahead = free
        self.length = self.back + ahead - 400
        self.room, self.beside = 0, None
        return self.length > SHORT

    def look_from(self, back, aside):
        """Can one see it from there all the way? Better not from in front: there are the rotors."""
        for place in [(back, aside, -60), (back, aside, 150)]:
            lines = [(self.at(self.length / 6 * n + 175, 0), self.camera(n / 6, place)) for n in range(7)]
            free = min([line.fraction for line in mod.trace_lines(lines, ignore=1)]) * 0.9
            place = [part * free for part in place]
            room = free if back < 0 else free * 0.7
            if room > self.room and is_air([self.camera(n / 12, place) for n in range(13)]):
                self.room, self.beside = room, place

    def at(self, flown, aside, higher=0):
        (x, y, z), (a, b) = self.over, self.ahead
        ahead = flown - self.back
        return x + a * ahead - b * aside, y + b * ahead + a * aside, z + higher

    def free(self, far):
        """How far all four next to each other have room."""
        rooms = [mod.trace_hull(self.at(0, aside), self.at(far, aside), 1, ignore=1) for aside in (-90, -30, 30, 90)]
        free = min([0 if room.start_solid else room.fraction * 3490 for room in rooms])
        side = 50 if far > 0 else -50
        places = [self.at(side * n, aside) for n in range(int(free / 50) + 1) for aside in (-90, 90)]
        return min(free, how_far_open(places) // 2 * 50)

    def seat(self, number, flown, gap):
        """Who comes first is in the first row and has nobody in front."""
        return self.at(flown + 350 - number % 32 // 4 * gap, number % 4 * 60 - 90)

    def camera(self, part, place):
        back, aside, high = place
        return self.at(self.length * part + 175 + back, aside, high)

    def watch(self, flown):
        """From where to see the plane: from beside it, or it flies over the camera where there is no room."""
        if self.room > ROOM:
            return [self.camera(part, self.beside) for part in (flown / self.length, 1)]
        x, y, z = self.at(self.length * 0.8, 0)
        below = mod.trace_lines([((x, y, z), (x, y, z - 150))], ignore=1)[0]
        return [(x, y, z - 135 * below.fraction)]

    def speed(self):
        return min(PLANE, self.length / 6)

    def fly(self):
        (x, y, z), (a, b, c) = self.at(175, 0), self.at(self.length + 175, 0)
        jet = plane.add((x, y, z + 130), yaw=self.yaw)
        plane.move(jet, [(a, b, c + 130)], seconds=self.length / self.speed())
        return jet


def ways_over(spot, up):
    return [Way(spot, up, yaw) for yaw in range(0, 180, 30)]


class Battle:
    def __init__(self):
        self.ring = Ring(min(length.float, max(15, mod.round.time_left - 15)))
        self.steps = [self.ring.light_up] * (BEAMS // 2) + [self.send_plane]  # what is to be done next
        self.waiting = [p.slot for p in sorted(mod.players(alive_only=True), key=lambda p: p.is_bot)]
        self.gap = min(110, 350 / max(1, (len(self.waiting) - 1) // 4))       # between two rows below the plane
        self.loot = random.sample(land.spots, min(len(land.spots), weapons.int))
        self.aims = list(self.loot)                # those no bot is on the way to
        self.lying = {}                            # what lies where
        self.led = {}                              # slots of bots: where they have to go, and since when
        self.way = None           # the way of the plane that brings the players
        self.aboard = {}          # slots of those who hang below it: when they are dropped
        self.flying = {}          # slots of all in the air: which way they fly, and until when
        self.landed = {}          # and since when the others are down
        self.before = {}          # where they were a second ago
        self.jumps, self.won = 0, False
        self.ticks, self.second = 0, mod.time      # see `clock`

    def send_plane(self):
        """On one of the longest ways, and where one sees it from outside."""
        if land.ways:
            longest = max([way.length for way in land.ways])
            ways = [way for way in land.ways if way.length > longest * 0.6]
            best = max([way.room for way in ways])
            self.way = random.choice([way for way in ways if way.room > best * 0.9] or ways)
            self.jet, self.begins = self.way.fly(), mod.time
            self.ends = mod.time + self.way.length / self.way.speed()

    def is_plane_there(self, seconds):
        return self.way is not None and mod.time + seconds < self.ends


# --- what lies and stands on the map ------------------------------------------------------------

def lay_down(spot):
    item, color = random.choice(LOOT)
    thing = mod.create_entity("armoury_entity")
    if thing:
        thing.key_value("item", str(item))
        thing.key_value("count", "1")
        thing.targetname, thing.origin = "battle", spot
        thing.spawn()
        thing.renderfx, thing.rendercolor, thing.renderamt = 19, color, 12     # a shell of light
        battle.lying[spot] = thing


def beams(many, color):
    """With this flag the client itself draws a thing as light, without a flicker while it moves."""
    lights = [mod.create_entity("info_target") for i in range(many)]
    # A beam, which fades upwards, 14 units wide, and flows.
    looks = {"targetname": "battle", "model": LIGHT, "flags": 1 << 29, "rendermode": 0x80, "scale": 140,
             "rendercolor": color, "renderamt": 255, "animtime": 20}
    mod.set_entities(list(looks), [[light] + list(looks.values()) for light in lights])
    for light in lights:
        light.set_size((-9000, -9000, -9000), (9000, 9000, 9000))              # seen from everywhere
    return lights


@plane.on_arrive
def away(jet):
    jet.remove()


def call_a_crate():
    """Another plane, over a place in the new ring."""
    ring = battle.ring
    skies = [(spot, up) for spot, up in land.skies if math.dist(spot[:2], ring.center[:2]) < ring.radius]
    if skies and crates.bool:
        way = max(ways_over(*random.choice(skies)), key=lambda way: way.length)
        near = min(way.back, 1400)                              # nobody waits long for it
        way.length, way.back = way.length - way.back + near, near
        battle.steps.append(way.fly)
        tasks.after(way.back / way.speed(), lambda: let_go(way.over, way.spot))


def let_go(over, spot):
    if battle:
        box = crate.add(over)
        box.gravity, box.euser1 = 0.2, beams(1, GOLD)[0]       # slowly, and a light shows where
        box.euser1.origin, box.euser1.angles = spot, over
        news.show(None, "A crate comes down.", 4)


@crate.on_touch
def open_crate(player, box):
    box.euser1.remove()
    box.remove()
    player.drop_slot(1)
    for thing in ("weapon_awp", "weapon_hegrenade", "item_assaultsuit"):
        player.give_item(thing)
    player.set_bpammo(WeaponId.AWP, 20)
    news.show(None, f"{player.name} has the crate!", 4)


@mod.timer(0.1, repeat=False)
def clean():
    """After a battle; and when the plugin was loaded anew in the middle of one."""
    global land
    land = land or Land()
    plane.clear()
    crate.clear()
    slots, things = [p.slot for p in mod.players()], mod.entities("armoury_entity") + mod.entities("info_target")
    for n in range(0, len(slots), 4):
        chores.append(lambda some=slots[n:n + 4]: put_down(some))
    for n in range(0, len(things), 10):
        chores.append(lambda some=things[n:n + 10]: take_away(some))


def put_down(slots):
    for player in [mod.player(slot) for slot in slots if mod.player(slot)]:
        if player.alive and player.gravity < 0.1:           # not down yet
            player.set_origin(mod.stand_spot(player.origin, 4000) or player.origin)
            player.set_velocity((0, 0, 0))
        no_more_flying(player)


def take_away(things):
    for thing in things:
        if thing.valid and thing.targetname == "battle":
            thing.remove()


# --- the round ----------------------------------------------------------------------------------

@mod.hook("server_activate", phase="post")
def new_map(ev):
    global battle, land
    battle = land = None                  # the old one takes memory, too
    chores.clear()
    land = Land()


@mod.hook("round_start", phase="post")
def new_round(ev=None):
    global battle
    if battle:
        zone.remove(battle.ring.place)
        top.clear()
        battle = None
        clean()


@mod.hook("freeze_time_end", phase="post")
def begin(ev=None):
    global battle
    if not wanted.bool or battle or mod.round.winner is not None:
        return
    if chores or not land or land.steps:                     # the map has only begun
        tasks.after(0.05, begin, name="begin")
        return
    if len(land.spots) < 20:
        mod.chat_all("There is not enough room for a battle on this map.")
        return
    battle = Battle()
    news.show(None, "The last one alive wins.", 5)


@mod.console_command("battle_now")
def at_once(player, words):
    if player is not None and not player.has_flag("e"):      # None is the console of the server
        return "Only an admin can begin a battle."
    wanted.set(1)
    if mod.round.winner is not None:                         # this one is over already
        return "The battle begins with the next round."
    new_round()
    for p in mod.players():
        if not p.alive and p.team in (Team.T, Team.CT):
            p.respawn()
    tasks.next_frame(begin)
    return "The battle begins" + (" in some seconds, when this map is known." if not land or land.steps else ".")


@mod.hook("player_spawn", phase="post")
def late(ev):
    if battle and ev.player.slot not in battle.waiting:
        battle.waiting.append(ev.player.slot)


@mod.hook("round_end_check", phase="pre")
def is_it_over(ev):
    """One is left: then the game finds by itself that a team has won."""
    if battle is None:
        return
    left = mod.players(alive_only=True)
    if len(left) > 1:
        if len({p.team for p in left}) == 1:
            tasks.after(0.01, split, name="split")
        return HookAction.SUPERCEDE
    if left and not battle.won:
        battle.won = True
        winner = data[left[0]]
        winner.wins += 1
        news.show(None, f"{left[0].name} is the last one alive!\nBattles won: {winner.wins}", 6)


@mod.hook("round_end", phase="pre")
def no_task_ends_it(ev):
    """Not the bomb (1, 7), the VIP (2, 3), an escape (4) or the hostages (11), but the time does."""
    if battle is None or ev.reason not in (1, 2, 3, 4, 7, 11):
        return
    left = mod.players(alive_only=True)
    if len(left) == 1:                # the game would let the VIP or the bomb decide
        winner = left[0].team
        tasks.after(0.01, lambda: mod.end_round(winner), name="won")
    if left:
        return HookAction.SUPERCEDE


def split():
    left = mod.players(alive_only=True)
    if len(left) > 1 and len({p.team for p in left}) == 1:
        random.shuffle(left)
        other = Team.CT if left[0].team == Team.T else Team.T
        for player in left[:len(left) // 2]:
            player.set_team(other)
        news.show(None, "Your friends are not your friends any more.", 5)


@mod.hook("buy_attempt", phase="pre")
def nothing_to_buy(ev):
    if battle:
        return HookAction.SUPERCEDE


# --- in the air ---------------------------------------------------------------------------------

def go_up(player):
    """Below the plane while it is there, else into the sky at once."""
    player.strip_weapons(keep_knife=True)
    number, battle.jumps, way = battle.jumps, battle.jumps + 1, battle.way
    flown = way and (mod.time - battle.begins) * way.speed()
    at = way and way.seat(number, flown, battle.gap)
    if battle.is_plane_there(2 + len(battle.aboard) * 0.1) and is_empty(at, player):
        player.set_origin(at)
        stay = (1.3 if player.is_bot else 4.5) + number * 0.2    # players see the first bots drop
        if not player.is_bot:
            camera.fly(player, way.watch(flown), battle.ends - mod.time, look_at=battle.jet)
        battle.aboard[player.slot] = min(mod.time + stay, battle.ends - 1)
        a, b = way.ahead
        take_off(player, (a * way.speed(), b * way.speed(), 0), battle.ends)
    elif land.skies:
        jump(player, number)


def jump(player, number):
    """Over one of the spots, never two in one place."""
    places = land.skies or [(spot, 1) for spot in land.spots]
    for n in range(number, number + 6):
        (x, y, z), up = places[n % len(places)]
        at = x, y, z + max(1, up - n // len(places) % 3 * 80)
        if is_empty(at, player):
            player.set_origin(at)
            return glide(player, free_way(at, 2) if player.is_bot else None)
    battle.waiting.append(player.slot)                                      # in a moment


def let_drop(player):
    if not player.alive or player.slot not in battle.flying:
        return
    way = free_way(player.origin, 4) if player.is_bot else None
    if way or not player.is_bot:
        glide(player, way)
    elif battle.is_plane_there(1):
        battle.aboard[player.slot] = mod.time + 0.3                         # a little further
    elif player.slot not in battle.waiting:
        jump(player, player.slot)                                           # there was only sea or roofs


def glide(player, way):
    """From here on players steer, and bots go straight to one of the spots or straight down."""
    if battle.aboard.pop(player.slot, None):
        tasks.after(0.4, lambda: trail(player))                           # when it is away from the others
    if not player.is_bot:
        camera.stop(player)
        for other in battle.flying:
            vfx.kill_beam(other, slot=player)
        player.set_angles((10, widest(player.origin), 0))
        news.show(player, "Look where you want to fly to.", 4)
    way, seconds = way or ((0, 0, -DROP if player.is_bot else -land.sink), 2 * FLIGHT)
    take_off(player, way, mod.time + seconds)


def widest(at):
    """The direction in which one can fly the farthest."""
    x, y, z = at
    turns = [math.radians(yaw) for yaw in range(0, 360, 20)]
    lines = [(at, (x + 3000 * math.cos(turn), y + 3000 * math.sin(turn), z - 3000 / FLY * land.sink)) for turn in turns]
    far = [line.fraction for line in mod.trace_lines(lines, ignore=1)]
    return far.index(max(far)) * 20


def free_way(at, tries):
    """Straight to a weapon, so fast that one sees them drop."""
    x, y, z = at
    aims = battle.aims if len(battle.aims) > 10 else land.spots
    near = [spot for spot in aims if math.dist(spot[:2], (x, y)) < FLY * FLIGHT / 2]
    for a, b, c in random.sample(near, min(len(near), tries)):
        if is_free(at, (a, b, c + 40)):
            battle.aims = [spot for spot in aims if spot != (a, b, c)]
            seconds = max(3, (z - c) / DROP, math.dist((a, b), (x, y)) / FLY)
            return ((a - x) / seconds, (b - y) / seconds, (c + 40 - z) / seconds), seconds
    return None


def take_off(player, way, until):
    battle.flying[player.slot] = way, until
    player.entity.flags = player.entity.flags & ~(ON_GROUND | CROUCHED) | UNSEEN
    player.set_gravity(0.01)
    player.set_velocity(way)
    if not player.is_bot:
        player.entity.viewmodel = ""                                      # no hands before the view


def trail(player):
    """For all who see it from the plane or from the ground; near the eyes it is only a wide ribbon."""
    color = random.choice([GREEN, BLUE, GOLD]) + (140,)
    for other in mod.players() if battle and player.slot in battle.flying else []:
        if not other.is_bot and (other.slot in battle.aboard or other.slot not in battle.flying):
            vfx.follow_trail(player, life=14, width=2, rgba=color, slot=other)


def heading(player):
    (x, y, z), until = battle.flying[player.slot]
    if not player.is_bot and player.slot not in battle.aboard:
        pitch, yaw = player.entity.v_angle[0], math.radians(player.entity.v_angle[1])
        x, y = FLY * math.cos(yaw), FLY * math.sin(yaw)
        z -= 5 * max(0, pitch - 10)                      # look down to be there sooner
        if math.hypot(*player.velocity[:2]) < FLY / 4:   # against a wall: down along it
            x, y, z = x * 0.3, y * 0.3, z - 250
    return x, y, z


def come_down(player):
    battle.flying.pop(player.slot)
    battle.aboard.pop(player.slot, None)
    battle.landed[player.slot] = mod.time
    no_more_flying(player)
    if player.is_bot:
        player.set_velocity((0, 0, -200))                    # it is right above its weapon
        battle.steps.append(lambda: lead(player.slot))


def lead(slot):
    """A bot goes to a weapon first, and in time to where the ring will be."""
    bot, ring, (old, since) = mod.player(slot), battle.ring, battle.led.get(slot, (None, 0))
    if not bot or not bot.alive or slot in battle.flying:
        return
    to, places = None, []
    if math.dist(bot.origin[:2], ring.center[:2]) > ring.radius - 50:
        to = old if old in ring.goals else random.choice(ring.goals)
    elif not bot.has_primary:
        if old and (math.dist(old, bot.origin) < 60 or mod.time > since + 8):
            battle.lying.pop(old, None)                      # there is nothing any more, or it is hard to get
        others = [spot for other, (spot, since) in battle.led.items() if other != slot]
        places = [spot for spot, thing in battle.lying.items() if thing.solid and spot not in others]
        to = min(places, key=lambda spot: math.dist(spot, bot.origin), default=None)
    if to is None:
        if battle.led.pop(slot, None):
            bot.bot_free()
    elif to != old or bot.bot_task not in ("go", "hold"):
        battle.led[slot] = to, mod.time
        if not bot.bot_go(to):
            battle.led.pop(slot)
            battle.lying.pop(to, None)                       # no way leads there


def no_more_flying(player):
    vfx.kill_beam(player)
    if not player.is_bot:
        camera.stop(player)
    if player.gravity < 0.1:
        player.set_gravity(1.0)
        player.entity.flags &= ~UNSEEN
        if player.alive and not player.is_bot and not player.entity.viewmodel:
            player.entity.viewmodel = "models/v_knife.mdl"


@mod.hook("player_trace_attack", phase="pre")
@mod.hook("player_take_damage", phase="pre")
def not_in_the_air(ev):
    """Nobody fights before they are down, and who comes down on a roof may jump off."""
    if not battle:
        return
    up = list(battle.flying) + battle.waiting
    down = mod.time - battle.landed.get(ev.victim.slot, 0)
    if ev.victim.slot in up or ev.attacker and ev.attacker.slot in up or ev.damage_bits & FALLING and down < 15:
        return HookAction.SUPERCEDE


# --- on the clock -------------------------------------------------------------------------------

@mod.timer(0.01)
def do_a_chore():
    """Between two battles: what the last one left, and what the next one has to know."""
    if chores:
        chores.pop(0)()
    elif land and land.steps:
        land.steps.pop(0)()


@mod.timer(0.019)
def clock():
    """About fifty times a second one thing, so that no frame of the server takes long."""
    if not battle:
        return
    battle.ticks += 1
    turn = battle.ticks % 4
    if turn == 0:
        steer()
    elif turn == 2 and mod.time >= battle.second:
        battle.second = mod.time + 1
        every_second()
    elif turn != 2 and battle.ring.moving:
        battle.ring.stand(turn // 2, 2)                      # every other beam
    else:
        do_the_next()


def do_the_next():
    if battle.steps:
        battle.steps.pop(0)()
    elif battle.waiting:
        player = mod.player(battle.waiting.pop(0))
        if player and player.alive:
            go_up(player)
    elif battle.loot:
        lay_down(battle.loot.pop())


def steer():
    dropped, rows = False, []
    here = {player.slot: player for player in mod.players()}
    for slot, (way, until) in list(battle.flying.items()):
        player = here.get(slot)
        if player is None:
            battle.flying.pop(slot)
            battle.aboard.pop(slot, None)
        elif not player.alive or player.on_ground or player.entity.waterlevel or mod.time > until:
            come_down(player)
        else:
            rows.append((player.entity, heading(player)))
            if not dropped and mod.time > battle.aboard.get(slot, mod.time):
                dropped = True                               # one by one
                battle.aboard[slot] = mod.time + 1
                battle.steps.append(lambda player=player: let_drop(player))
    mod.set_entities(["velocity"], rows)


def every_second():
    ring = battle.ring
    if mod.time > ring.until and ring.stage < len(STAGES):
        battle.steps.append(ring.go_on)
    (x, y, z), radius = ring.now()
    alive = sorted(mod.players(alive_only=True), key=lambda p: -math.dist(p.origin, ring.center))
    left, hurts, burnt = len(alive), 2 + 3 * ring.stage, []
    clock, says = max(0, ring.until - mod.time), "The ring closes in" if ring.moving else "The ring stands still"
    says += f"  {clock // 60:.0f}:{clock % 60:02.0f}     {left} left"
    for player in alive:
        outside, text = math.dist(player.origin[:2], (x, y)) - radius, says
        if outside > 0:
            text += f"\n{outside / 39:.0f} m to the ring: run {arrow(player, (x, y))}"
            if player.slot not in battle.flying and left > 1:               # not the last one of all
                left -= player.health <= hurts
                burnt.append(player)
        if player.is_bot and player.slot % 3 == int(mod.time) % 3:          # not all at once
            battle.steps.append(lambda slot=player.slot: lead(slot))
        top.show(player, text, 1.5)
        moved = math.dist(battle.before.get(player.slot, (0, 0, 0)), player.origin)
        if moved == 0 and not player.on_ground and not is_empty(player.origin, player):
            jump(player, player.slot + int(mod.time))        # some maps teleport all to one place
        elif moved < 40 and player.slot in battle.flying and player.slot not in battle.aboard:
            come_down(player)                                # caught on a ledge
        battle.before[player.slot] = player.origin
    for player in burnt:                 # last of all: `is_it_over` is not asked while this runs
        player.damage(hurts)


def arrow(player, to):
    x, y, z = player.origin
    turn = (math.degrees(math.atan2(to[1] - y, to[0] - x)) - player.entity.v_angle[1]) % 360
    return "^" if turn < 45 or turn > 315 else "<<<" if turn < 180 else ">>>"


# --- who has won --------------------------------------------------------------------------------

@mod.chat_command("/wins")
def table(player, words):
    best = sorted(mod.players(), key=lambda p: -data[p].wins)
    rows = [f"{i + 1}. {p.name}  {data[p].wins}" for i, p in enumerate(best[:8]) if data[p].wins]
    news.show(player, "Battles won\n" + ("\n".join(rows) or "nobody yet"), 6)
    return HookAction.SUPERCEDE
