import time
t = time.gmtime(86400 * 365); print(t, t.tm_year, t[0], t.tm_yday, tuple(t)[:3], len(t)); print(time.strftime("%Y-%m-%d %H:%M:%S", t), time.asctime(t), time.strptime("2024-05-06", "%Y-%m-%d"))
a = time.time(); b = time.monotonic(); c = time.perf_counter(); print(isinstance(a, float), a > 1.7e9, time.monotonic() >= b, time.perf_counter() >= c, isinstance(time.time_ns(), int)); l = time.localtime(); print(l.tm_year > 2023, len(time.strftime("%H:%M:%S")), len(time.ctime()), time.mktime(time.localtime(1000000)) == 1000000.0)
def x(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
x(lambda: time.strftime(5)); x(lambda: time.localtime("a")); x(lambda: time.strftime("%Y", (1, 2)))
