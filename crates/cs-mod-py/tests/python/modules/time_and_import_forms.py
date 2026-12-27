import time, math as m
from math import sqrt as root, pi
from collections import (Counter, defaultdict)
import collections.abc, json as j
print(root(16), round(pi, 3), m.floor(2.5), Counter("aa"), j.dumps([1]), collections.abc.Sized.__name__, m is math if False else m.__name__)
a = time.time(); b = time.monotonic(); print(a > 1.6e9, time.monotonic() >= b, time.perf_counter() >= 0, isinstance(time.time_ns(), int)); g = time.gmtime(86400 * 365); print(g.tm_year, g.tm_mon, g.tm_mday, g[3], g.tm_wday, time.strftime("%Y-%m-%d %H:%M", g), len(time.strftime("%H:%M:%S")))
def late(): import random; return random.randint(3, 3)
print(late())
try: from math import nothing
except ImportError as e: print(type(e).__name__)
try: import numpy_not_here
except ModuleNotFoundError as e: print(e, e.name)
try: import numpy_not_here as np
except ImportError: np = None
print(np)
