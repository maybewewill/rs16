# {{name}}: /thunder buys a heavy Desert Eagle whose hits call down lightning.
from cs16 import Color, Weapon, WeaponId, mod, vfx


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


# It looks like the weapon it is made of. What is left out here is as with that one, too.
thunder = Weapon.custom(
    "{{id}}",
    WeaponId.DEAGLE,
    "Thunder",
    damage=1.6,  # times that of a Desert Eagle
    fire_rate=0.6,  # 6 shots in the time of 10
    clip=4,
    reserve=20,
    speed=230,  # how fast one runs with it; a Desert Eagle has 250
    price=2000,
    fire_sound="weapons/electro5.wav",  # a file of the game, so every player has it
    # Own models: v_model="models/thunder/v_thunder.mdl", p_model=..., w_model=...
)


@thunder.on_hit
def lightning(player, victim, damage, hit_group):
    x, y, z = victim.origin
    vfx.laser_beam((x, y, z), (x, y, z + 600), (120, 170, 255, 255), 4, 40, 40)
    vfx.aura_light((x, y, z), 40, (120, 170, 255), 3)
    victim.set_velocity((0, 0, 300))  # up into the air


@mod.chat_command("/thunder")
def buy(player, args):
    if player.buy_custom_weapon(thunder.id):
        player.chat(f"{Color.GREEN}Thunder{Color.DEFAULT} is in your hands.")
    else:
        player.chat(f"Thunder costs ${thunder.cost} and is for the living.")
