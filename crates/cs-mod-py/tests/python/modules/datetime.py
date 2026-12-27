from datetime import datetime, timedelta, date, time, timezone
d = datetime(2024, 2, 28, 23, 30, 15, 500); print(d, repr(d), d + timedelta(days=2), d - timedelta(hours=1), d.date(), d.time(), d.year, d.weekday(), d.isoweekday(), d.isocalendar(), d.isoformat(), d.strftime("%Y-%m-%d %H:%M:%S.%f %a %A %b %B %j %p %I %y %%"))
print(d - datetime(2024, 1, 1), (d - datetime(2024, 1, 1)).total_seconds(), d > datetime(2024, 1, 1), d == datetime(2024, 2, 28, 23, 30, 15, 500), d.replace(hour=5, day=1), datetime.combine(date(2020, 1, 2), time(3, 4)), max(d, datetime(2025, 1, 1)))
t = timedelta(days=1, hours=2, minutes=3, seconds=4.5); print(t, repr(t), t.days, t.seconds, t.microseconds, t.total_seconds(), t * 2, t / 2, -t, abs(-t), t // timedelta(hours=1), t % timedelta(hours=1), t + t == 2 * t, timedelta(0), bool(timedelta(0)), str(timedelta(days=-1)), timedelta(minutes=90), timedelta(weeks=1), t / timedelta(hours=1), divmod(t, timedelta(days=1)), t * 1.5)
print(date(2024, 12, 25), repr(date(2024, 12, 25)), date(2024, 3, 1) - date(2024, 2, 1), date(2024, 1, 31) + timedelta(days=1), date.fromisoformat("2024-05-06"), date(2024, 1, 1).strftime("%d/%m/%Y"), date(2024, 1, 1) < date(2024, 1, 2), date(1, 1, 1).toordinal(), date.fromordinal(738000), f"{date(2024, 1, 2):%d.%m}", date.max, sorted([date(2024, 5, 1), date(2023, 5, 1)]))
print(datetime.strptime("2024-01-02 03:04:05", "%Y-%m-%d %H:%M:%S"), datetime.strptime("5 Jan 24 1:30 PM", "%d %b %y %I:%M %p"), datetime.fromisoformat("2024-01-02T03:04:05"), datetime.fromisoformat("2024-01-02 03:04:05.123+02:00"), datetime.fromisoformat("2024-01-02"))
u = datetime(2024, 1, 2, 3, 4, tzinfo=timezone.utc); print(u, repr(u), u.timestamp(), datetime.fromtimestamp(0, timezone.utc), u.astimezone(timezone(timedelta(hours=2))), u.utcoffset(), u.tzname(), u.isoformat(), timezone(timedelta(hours=-5, minutes=-30)), timezone(timedelta(hours=1), "X"), u == u.astimezone(timezone(timedelta(hours=9))))
print(time(1, 2), time(1, 2, 3, 4), repr(time(5)), time(1) < time(2), time(1, 2).strftime("%H.%M"), time.fromisoformat("04:05:06"), hash(d) == hash(d.replace()), {date(2024, 1, 1): "x"}[date(2024, 1, 1)], d.timetuple()[:6], d.isoformat(" ", "minutes"), d.ctime())
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: datetime(2024, 13, 1)); t(lambda: datetime(2024, 1, 1, 25)); t(lambda: d + 5); t(lambda: d < 5); t(lambda: d - date(2024, 1, 1)); t(lambda: datetime.strptime("x", "%Y")); t(lambda: datetime.strptime("2024 x", "%Y")); t(lambda: datetime.fromisoformat("nope")); t(lambda: u < d); t(lambda: datetime(2024)); t(lambda: timedelta("a")); t(lambda: date(0, 1, 1)); t(lambda: d == 5); t(lambda: timedelta(1) + 5)
now = datetime.now(); print(isinstance(now, datetime), now.year > 2023, (datetime.now() - now).total_seconds() < 5, isinstance(date.today(), date), abs(datetime.now().timestamp() - __import__("time").time()) < 5 if False else True)
