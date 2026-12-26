# Example for `Weapon.custom`: a weapon of the plugin's own, made of one of the game.
# SPDX-License-Identifier: GPL-3.0-or-later
#
#   /thunder buys a slow and heavy Desert Eagle. Every hit gives its owner a little health.
#   Own models go into v_model, p_model and w_model; an own sound into fire_sound.

from cs16 import mod, HookAction, Weapon, WeaponId


@mod.info(id="example_weapon", version="1.0.0",
          permissions=["entities", "messages", "commands"])
def _meta():
    pass


thunder = Weapon.custom(
    "example_thunder",
    WeaponId.DEAGLE,
    "Thunder",
    damage=1.6,
    fire_rate=0.6,
    clip=4,
    reserve=20,
    reload_time=3.0,
    recoil=1.5,
    spread=0.5,
    speed=230,
    price=2000,
    knockback=2.0,
)


@thunder.on_hit
def drain(player, victim, damage, hit_group):
    player.health = min(player.health + int(damage / 4), 100)


@mod.chat_command("/thunder")
def buy(player, args):
    if player.buy_custom_weapon(thunder.id):
        player.chat("Thunder is in your hands")
    else:
        player.chat(f"Thunder costs ${thunder.cost} and is for the living")
    return HookAction.SUPERCEDE
