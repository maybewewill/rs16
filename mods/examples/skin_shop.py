# Example for `Skins` with prices: players earn points and buy skins that stay theirs.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /skins opens the menu. Who chooses a skin with a price pays once and has it from then on, on
#   every map and after a restart of the server.

from cs16 import mod, Hud, PlayerData, Skins


@mod.info(id="example_skin_shop", version="1.0.0", permissions=["entities", "messages", "storage"])
def _meta():
    pass


data = PlayerData(points=0, kills=0)
skins = Skins("/skins", title="Skins", currency=(data, "points"))

skins.add("Arctic Avenger", model="arctic", team="t", price=50)
skins.add("Guerilla", model="guerilla", team="t", price=50)
skins.add("SAS", model="sas", team="ct", price=50)
skins.add("GIGN", model="gign", team="ct", price=50)
# Nobody can buy this one: it is for 100 kills.
skins.add("VIP", model="vip", prize=True)
# Weapons, with your own files in models/:
# skins.add("Gold", weapon="ak47", view="models/v_gold_ak47.mdl", price=500)

purse = Hud("points", x=0.02, y=0.25, color=(255, 200, 0))


@mod.hook("player_killed", phase="post")
def killed(ev):
    killer = ev.attacker
    if not killer or killer == ev.victim:
        return
    me = data[killer]
    me.points += 10
    me.kills += 1
    purse.show(killer, f"{me.points} points: /skins", seconds=4)
    if me.kills == 100 and skins.give(killer, "VIP"):
        mod.print_all(f"{killer.name} has 100 kills and wears the VIP skin now")
        skins.choose(killer, "VIP")
