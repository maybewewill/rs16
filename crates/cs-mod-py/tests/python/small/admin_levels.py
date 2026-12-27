flags = {"kick": "c", "ban": "d", "map": "f"}; admins = {"STEAM_0:1:1": "abcdef", "STEAM_0:1:2": "c"}
def may(who, what): return flags[what] in admins.get(who, "")
for who in ("STEAM_0:1:1", "STEAM_0:1:2", "STEAM_0:0:9"): print(who, {w: may(who, w) for w in flags})
