# Zombies: a whole game mode from the classes of docs/MODDING.md, section 4.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /zombies   admins start and stop the mode
#   /shop      grenades and armor for humans, a thicker skin for zombies
#   /special   a cure for points
#   /skins     looks for the humans
#   /top       the best of this server
#
# When the round starts, everybody has 15 seconds to find a good place. Then one player in eight
# becomes a zombie. Whom a zombie would kill becomes a zombie, too; a zombie that dies is back
# after 5 seconds. The humans win when somebody of them is left at the end of the round.

from cs16 import mod, GameMode, Hud, PlayerClass, PlayerData, Scheduler, Shop, Skins


@mod.info(id="zombies", version="1.0.0",
          permissions=["entities", "menus", "storage", "messages", "commands", "timers"])
def _meta():
    pass


# ---- Settings ----

# True: every map starts with this mode. False: an admin starts it with /zombies.
AUTO = True

# The look of the zombies: the name of a folder in models/player. This one is in every
# Counter-Strike, and a green glow makes a zombie of it. A model of your own must be made for
# players of Counter-Strike (it has 111 sequences): monsters of Half-Life do not work.
ZOMBIE_MODEL = "guerilla"

# The sounds are in every Half-Life. Your own ones go into the folder sound/ of the server, and
# the players download them.
SOUND_ZOMBIES = "zombie/zo_alert10.wav"
SOUND_HUMANS = "radio/ctwin.wav"

# ---- Who is who ----

zombie = PlayerClass("Zombie", health=1500, speed=275, gravity=0.8, model=ZOMBIE_MODEL,
                     glow=(0, 160, 0), knife_damage=70, weapons=[])

mode = GameMode("Zombies", countdown=15, infect=True, respawn=5, respawn_as="zombies",
                time_wins="humans", auto=AUTO)
mode.side("humans", team="ct", text="The humans live!", sound=SOUND_HUMANS)
mode.side("zombies", zombie, team="t", first=0.125,
          text="The zombies have eaten everybody!", sound=SOUND_ZOMBIES)

points = PlayerData(points=0)
tasks = Scheduler()
news = Hud("news", y=0.25, color=(120, 255, 120), priority=2)
count = Hud("count", x=0.02, y=0.2, color=(200, 200, 200))


@zombie.ability("Leap", key="use", cooldown=6)
def leap(player):
    return player.leap(650, up=320)         # False in the air: then there is no need to wait


@zombie.on_begin
def becomes_zombie(player):
    player.chat("You are a zombie. Bite with the knife, leap with E.")
    player.screen_fade(duration=0.6, hold=0.1, rgba=(0, 160, 0, 120))


# ---- The round ----

@mode.on_countdown
def countdown(left):
    if left <= 10:
        news.show(None, f"The infection comes in {left}", seconds=1.2)


@mode.on_begin
def begin():
    first = ", ".join(player.name for player in mode.players("zombies"))
    mod.dhud(f"First zombie: {first}", y=0.3, rgb=(120, 255, 120), hold=5)      # big letters


@mode.on_infect
def infect(player, by):
    points[by].points += 1
    news.show(None, f"{by.name} has bitten {player.name}", seconds=3)


@mode.on_end
def end(winner):
    if winner == "humans":
        for player in mode.players("humans"):
            points[player].points += 3
            player.chat("You have survived: +3 points")


@tasks.every(1.0)
def show_count():
    if mode.running():
        humans, zombies = len(mode.players("humans")), len(mode.players("zombies"))
        if zombies:
            count.show(None, f"Humans: {humans}\nZombies: {zombies}", seconds=1.5)


# ---- The shop: things for the money of the game, and for points ----

shop = Shop("Shop", command="/shop")


@shop.item("Grenade", 600, per_round=3, team="ct")
def grenade(player):
    player.give_item("weapon_hegrenade")


@shop.item("Armor", 1000, team="ct")
def armor(player):
    if player.armor >= 100:
        return "You have armor"             # a text or False: the player keeps the money
    player.set_armor(100)


@shop.item("Thick skin: +1000 health", 2000, per_round=1, player_class=zombie)
def thick_skin(player):
    player.health += 1000


special = Shop("Shop for points", command="/special", currency=(points, "points"))


@special.item("Cure", 10, per_round=1, player_class=zombie)
def cure(player):
    if len(mode.players("zombies")) < 2:
        return "You are the last zombie"
    mode.put(player, "humans")


# ---- Looks for the humans ----

skins = Skins("/skins", title="Skins")
skins.add("SAS", model="sas", team="ct")
skins.add("GIGN", model="gign", team="ct")
skins.add("VIP", model="vip", team="ct", access="t")      # for admins with the flag t


# ---- Commands ----

@mod.chat_command("/zombies")
def start_or_stop(player, args):
    if not player.has_flag("h"):
        player.chat("This is only for admins")
    elif mode.stop():
        mod.chat_all("The zombies are gone")
    else:
        mode.start()


@mod.chat_command("/top")
def top(player, args):
    best = sorted(mod.players(), key=lambda p: points[p].points, reverse=True)[:3]
    for place, other in enumerate(best, 1):
        player.chat(f"{place}. {other.name}: {points[other].points} points")
