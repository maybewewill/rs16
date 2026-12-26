# ReStrike Community Plugin: AntiFlood, Rotating Localized AdManager & /report
# SPDX-License-Identifier: GPL-3.0-or-later

from cs16 import mod, HookAction


@mod.info(
    id="antiflood_admanager",
    name="AntiFlood & AdManager",
    version="1.0.0",
    author="ReStrike",
    description="0.75s chat flood guard, rotating localized EN/RU server tips, and /report to the log and the admins",
    permissions=["entities", "messages", "timers", "commands", "cvars", "admins"],
)
def _meta():
    pass


last_chat_time = {}
ad_keys = ["AD_1", "AD_2", "AD_3"]
ad_cursor = 0


@mod.hook("player_say", phase="pre", priority=-5)
def on_say(ev):
    msg = ev.message.strip()
    if msg.startswith("/report"):
        return HookAction.CONTINUE
    now = mod.time
    prev = last_chat_time.get(ev.slot, -999.0)
    if now - prev < 0.75:
        ev.player.chat(ev.player.tr("FLOOD_WARN"))
        return HookAction.SUPERCEDE
    last_chat_time[ev.slot] = now
    return HookAction.CONTINUE


@mod.hook("client_disconnect", phase="post")
def on_disconnect(ev):
    last_chat_time.pop(ev.slot, None)


@mod.timer(60.0, repeat=True)
def broadcast_ad():
    global ad_cursor
    key = ad_keys[ad_cursor % len(ad_keys)]
    ad_cursor += 1
    for p in mod.players():
        p.chat(p.tr(key))


@mod.chat_command("/report")
def cmd_report(player, args):
    trimmed = args.strip()
    if not trimmed:
        player.chat(player.tr("REPORT_USAGE"))
        return HookAction.SUPERCEDE
    parts = trimmed.split(" ", 1)
    target = parts[0]
    reason = parts[1].strip() if len(parts) > 1 else "unspecified"
    mod.log(f"report: {player.name} about {target}: {reason} (map {mod.map_name})")
    for p in mod.players():
        if p.has_flag("c"):
            p.chat(p.tr("REPORT_ADMIN", name=player.name, target=target, reason=reason))
    player.chat(player.tr("REPORT_SENT", target=target))
    return HookAction.SUPERCEDE
