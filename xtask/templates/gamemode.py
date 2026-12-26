# {{name}}: one bullet each. A hit kills and gives the next bullet; the knife always works.
from cs16 import HookAction, Scheduler, WeaponId, mod

WINS = 10  # kills that win the round
RESPAWN = 2  # seconds

tasks = Scheduler()
kills = {}  # slot -> kills in this round


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


@mod.hook("round_start")
def new_round(ev):
    kills.clear()


@mod.hook("player_spawn", phase="post")
def armed(ev):
    ev.player.strip_weapons(keep_knife=True)
    ev.player.give_item("weapon_deagle")
    load(ev.player)


def load(player):
    player.set_weapon_clip(WeaponId.DEAGLE, 1)
    player.set_bpammo(WeaponId.DEAGLE, 0)


@mod.hook("player_take_damage")
def every_hit_kills(ev):
    if ev.attacker is not None and ev.attacker.slot != ev.victim.slot:
        ev.damage = 1000
        return HookAction.OVERRIDE


@mod.hook("player_killed", phase="post")
def killed(ev):
    killer = ev.killer
    if killer is None or killer.slot == ev.victim.slot:
        return
    load(killer)
    kills[killer.slot] = kills.get(killer.slot, 0) + 1
    if kills[killer.slot] == WINS:
        mod.center_print(f"{killer.name} wins!")
        mod.server_exec("sv_restartround 3")


@tasks.every(RESPAWN)
def back():
    for player in mod.players():
        if not player.alive:
            player.respawn()  # also who joined late, for this round may never end


@mod.hook("round_end_check")
def the_round_goes_on(ev):
    return HookAction.SUPERCEDE  # also when a team is dead


@mod.hook("can_buy_item")
def nothing_to_buy(ev):
    return HookAction.SUPERCEDE


@tasks.every(1)
def score():
    best = sorted(kills.items(), key=lambda pair: -pair[1])[:3]
    lines = [f"{mod.player(slot).name}: {n}" for slot, n in best if mod.player(slot)]
    if lines:
        mod.hud("\n".join(lines), 0.02, 0.2, hold=1.2, fadein=0, fadeout=0)
