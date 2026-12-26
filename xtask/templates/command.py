# {{name}}: /heal for everybody, /slap NAME for admins.
from cs16 import Color, mod


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


healed = []  # the slots of who was healed in this round


@mod.hook("round_start")
def new_round(ev):
    healed.clear()


@mod.chat_command("/heal")
def heal(player, args):
    if not player.alive:
        player.chat("Only the living can be healed.")
    elif player.slot in healed:
        player.chat("Only once in a round.")
    else:
        healed.append(player.slot)
        player.set_health(100)
        player.chat(f"{Color.GREEN}You are healthy again.")


@mod.chat_command("/slap")
def slap(player, args):
    if not player.has_flag("d"):  # the flags are in configs/admins.toml
        player.chat("This is for admins.")
        return
    name = args.strip().lower()
    for other in mod.players(alive_only=True):
        if name and name in other.name.lower():
            other.slap(5)
            mod.chat_all(f"{player.name} slapped {other.name}.")
            return
    player.chat("/slap NAME: nobody alive has this in the name.")
