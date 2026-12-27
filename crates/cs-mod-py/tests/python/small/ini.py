text = """[weapons]
ak47 = 30, 2500
awp=100 , 4750
; comment
[game]
friendly = yes
rate = 1.5
"""
def value(v):
    v = v.strip()
    if "," in v: return [value(x) for x in v.split(",")]
    if v in ("yes", "no"): return v == "yes"
    for kind in (int, float):
        try: return kind(v)
        except ValueError: pass
    return v
conf = {}
for line in text.splitlines():
    line = line.strip()
    if not line or line[0] in ";#": continue
    if line.startswith("["): part = conf.setdefault(line[1:-1], {})
    else: k, _, v = line.partition("="); part[k.strip()] = value(v)
print(conf)
