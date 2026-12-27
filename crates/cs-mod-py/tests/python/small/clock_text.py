def clock(s): m, s = divmod(int(s), 60); h, m = divmod(m, 60); return f"{h}:{m:02}:{s:02}" if h else f"{m}:{s:02}"
print([clock(s) for s in (0, 5, 65, 3599, 3600, 45296.9)])
