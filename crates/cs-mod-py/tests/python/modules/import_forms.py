import math as m, json
from math import pi as PI, sqrt
import collections.abc
import collections
from collections import *
from random import seed
print(m.floor(1.5), round(PI, 2), sqrt(4), deque([1]), collections.deque is deque, isinstance([], collections.abc.Sized), json.dumps(1), m.__name__, type(m).__name__)
def f():
    import string
    from itertools import chain as c
    return string.digits, list(c([1], [2]))
print(f())
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
def a(): import nope
t(a)
def b(): import nope.sub
t(b)
def c(): m.nothing
t(c)
try:
    import numpy_like_nothing as np
except ImportError:
    np = None
print(np)
class K:
    import math
    r = math.sqrt(9)
print(K.r, K.math.floor(2.5))
