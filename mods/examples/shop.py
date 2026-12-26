# Example for `Shop`: a menu of things with prices.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /shop      sells for the money of the game
#   /points    sells for points, one for each kill, that are kept when the player leaves

from cs16 import mod, PlayerData, Shop


@mod.info(id="example_shop", version="1.0.0",
          permissions=["menus", "entities", "storage", "messages"])
def _meta():
    pass


shop = Shop("Shop", command="/shop")


# The function gives the player what they paid for.
@shop.item("100 health", 1500, per_round=1)
def health(player):
    if player.health >= 100:
        return "You are healthy"        # a text or False: the player keeps the money
    player.health = 100


@shop.item("Grenade", 500, team="ct")
def grenade(player):
    player.give_item("weapon_hegrenade")


data = PlayerData(points=0)
points = Shop("Shop for points", command="/points", currency=(data, "points"))


@points.item("Low gravity for this life", 3, per_map=5)
def gravity(player):
    player.gravity = 0.5


@points.item("$5000", 2, access="t")    # only for admins with the flag t
def money(player):
    player.add_money(5000)


@mod.hook("player_killed", phase="post")
def on_kill(ev):
    if ev.killer is not None and ev.killer.slot != ev.victim.slot:
        data[ev.killer].points += 1
