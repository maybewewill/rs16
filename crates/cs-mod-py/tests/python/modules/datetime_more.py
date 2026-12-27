from datetime import datetime, timedelta, date, time, timezone
a = datetime(2024, 2, 28, 23, 30); b = a + timedelta(hours=1, days=1); print(a, b, repr(b), b - a, (b - a).total_seconds(), a < b, a.isoformat(), a.date(), a.time(), a.weekday(), a.strftime("%d.%m.%Y %H:%M:%S %A %b %j %y %I%p %%"), a.replace(year=2025), a.timestamp() > 0)
d = date(2024, 12, 31); print(d, d + timedelta(1), d.isoweekday(), d.isocalendar()[1], (date(2024, 3, 1) - date(2024, 2, 1)).days, d.strftime("%B %d"), date.fromisoformat("2024-05-06"), datetime.fromisoformat("2024-05-06T07:08:09"), datetime.strptime("06/05/2024 10:11", "%d/%m/%Y %H:%M"), time(5, 6), d.timetuple().tm_yday)
t = timedelta(days=1, hours=25, minutes=61, seconds=5); print(t, repr(t), t.days, t.seconds, t * 2, t / 2, -timedelta(hours=1), abs(timedelta(-1)), timedelta(hours=5) // timedelta(hours=2), timedelta(minutes=90) > timedelta(hours=1), str(timedelta(0)), timedelta(milliseconds=1500), sum([timedelta(1), timedelta(2)], timedelta()))
u = datetime(2024, 1, 1, tzinfo=timezone.utc); print(u, u.isoformat(), u.timestamp(), datetime.fromtimestamp(0, timezone.utc), u.astimezone(timezone(timedelta(hours=2)))); 
for f in (lambda: datetime(2024, 13, 1), lambda: date(2023, 2, 29), lambda: datetime.strptime("x", "%Y"), lambda: a + 5, lambda: a < d, lambda: a - u, lambda: date.fromisoformat("bad")):
    try: print(f())
    except Exception as e: print(type(e).__name__, e)
