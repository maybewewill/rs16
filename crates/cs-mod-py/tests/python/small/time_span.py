def span(text):
    units = {"s": 1, "m": 60, "h": 3600, "d": 86400}; total = 0; n = ""
    for c in text:
        if c.isdigit(): n += c
        elif c in units and n: total += int(n) * units[c]; n = ""
        else: raise ValueError(f"bad letter {c!r} in {text!r}")
    return total + (int(n) if n else 0)
for t in ("5m", "1h30m", "2d", "90", "x5"):
    try: print(t, span(t))
    except ValueError as e: print(e)
