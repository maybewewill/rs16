# {{name}}: /thunder buys a Desert Eagle that hits twice as hard and throws people back.
from cs16 import Color, CustomWeapon, WeaponId, mod

PRICE = 2000


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


mod.register_custom_weapon(
    CustomWeapon(
        "thunder",
        WeaponId.DEAGLE,  # it looks, sounds and shoots like this one, except for what follows
        "Thunder",
        damage_mult=2.0,
        clip_size=5,
        recoil_mult=1.5,
        knockback=4.0,
        # Own models: v_model="models/thunder/v_thunder.mdl", p_model=..., w_model=...
    )
)


@mod.chat_command("/thunder")
def buy(player, args):
    if not player.alive:
        player.chat("Only the living can carry weapons.")
    elif player.money < PRICE:
        player.chat(f"It costs ${PRICE}.")
    else:
        player.add_money(-PRICE)
        player.give_custom_weapon("thunder")
        player.set_bpammo(WeaponId.DEAGLE, 35)
        player.chat(f"{Color.GREEN}Thunder{Color.DEFAULT} is in your hands.")
