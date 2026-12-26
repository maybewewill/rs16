# {{name}}: /shop opens a menu with things to buy.
from cs16 import Color, mod


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


def health(player):
    player.set_health(100)


def armor(player):
    player.set_armor(100)


def grenade(player):
    player.give_item("weapon_hegrenade")


# What it is called, what it costs, what it does. A new line here is a new line in the menu.
GOODS = [
    ("Full health", 1000, health),
    ("Armor and helmet", 800, armor),
    ("HE grenade", 300, grenade),
]


@mod.chat_command("/shop")
def shop(player, args):
    menu = mod.menu("Shop", buy)
    for number, (name, price, _) in enumerate(GOODS):
        # A line that is not enabled is grey, and its key does nothing.
        menu.add_item(f"{name} \\y${price}", str(number), enabled=player.money >= price)
    player.show_menu(menu)


def buy(player, number):
    if number == "":  # the player closed the menu
        return
    name, price, give = GOODS[int(number)]
    # The menu may have been open for a while: look again.
    if not player.alive or player.money < price:
        player.chat("You cannot buy this now.")
        return
    player.add_money(-price)
    give(player)
    player.chat(f"{Color.GREEN}{name}{Color.DEFAULT} is yours.")
