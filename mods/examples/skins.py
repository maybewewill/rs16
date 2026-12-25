# Example for `Skins`: players choose their looks in a menu.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /skins opens the menu. The server remembers the choice of each player.
#
# Players with the original game download the files from the server, so a new skin is a file in the
# folder of the server and one line here. If a file is missing, the log of the server names it, and
# the skin is not in the menu.

from cs16 import mod, Skins


@mod.info(id="example_skins", version="1.0.0", permissions=["entities"])
def _meta():
    pass


skins = Skins("/skins", title="Skins")

# Player models: the name of a folder in models/player. These are in every Counter-Strike.
skins.add("Arctic Avenger", model="arctic", team="t")
skins.add("Guerilla", model="guerilla", team="t")
skins.add("SAS", model="sas", team="ct")
skins.add("GIGN", model="gign", team="ct")
# Only for admins with the flag t.
skins.add("VIP", model="vip", access="t")

# Weapons: `view` is what the player sees in the own hands, `hand` what the others see, `world`
# the weapon on the ground. Each may be left out. Put your files into models/ and take the # away:
# skins.add("Gold", weapon="ak47", view="models/v_gold_ak47.mdl",
#           hand="models/p_gold_ak47.mdl", world="models/w_gold_ak47.mdl")
