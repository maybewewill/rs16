# {{name}}: /medkit throws a medkit; who walks over it is healed.
import math

from cs16 import HookAction, mod, vfx

MODEL = "models/w_medkit.mdl"  # every player has these two files
SOUND = "items/smallmedkit1.wav"
HEALS = 25
LASTS = 30  # seconds


@mod.info(id="{{id}}", name="{{name}}", version="0.1.0")
def info():
    pass


# Files have to be named before the map starts.
mod.precache_model(MODEL)
mod.precache_sound(SOUND)


@mod.chat_command("/medkit")
def throw(player, args):
    if not player.alive:
        return
    kit = mod.create_entity("info_target")
    kit.classname = "medkit"
    kit.model = MODEL
    kit.set_size((-12, -12, 0), (12, 12, 12))
    kit.solid = 1  # one walks through it, and the hook `touch` is called
    kit.movetype = 6  # it flies, falls and lies on the floor
    yaw = math.radians(player.entity.v_angle[1])
    ahead = (math.cos(yaw), math.sin(yaw))
    x, y, z = player.origin
    kit.origin = (x + ahead[0] * 48, y + ahead[1] * 48, z)  # not in the hands of who throws it
    kit.velocity = (ahead[0] * 300, ahead[1] * 300, 200)
    kit.nextthink = mod.time + LASTS


@mod.hook("touch")
def touched(ev):
    kit = ev.entity
    if kit.classname != "medkit":
        return
    player = mod.player(ev.other.index - 1)
    if player is None or not player.alive or player.health >= 100:
        return
    player.set_health(min(100, player.health + HEALS))
    player.emit_sound(SOUND)
    vfx.shockwave_ring(kit.origin, 80, (0, 255, 80, 255), 4, 6)
    kit.remove()


@mod.hook("think")
def too_old(ev):
    if ev.entity.classname == "medkit":
        ev.entity.remove()
        return HookAction.HANDLED
