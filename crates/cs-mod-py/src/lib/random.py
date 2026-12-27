"""The module `random`. After `seed(x)` the numbers are those of Python itself."""

from _native import (choice, getrandbits, randint, random, randrange, sample_of as _sample, seed,
                     shuffle, uniform)
from bisect import bisect as _bisect
from math import cos as _cos, exp as _exp, floor as _floor, log as _log, pi as _pi, sin as _sin
from math import sqrt as _sqrt

_next_gauss = None
_native_seed = seed


def seed(a=None, version=2):
    global _next_gauss
    _native_seed(a, version)
    _next_gauss = None


def sample(population, k, *, counts=None):
    if counts is None:
        return _sample(population, k)
    population = list(population)
    ends = []
    total = 0
    for count in counts:
        total += count
        ends.append(total)
    if len(ends) != len(population):
        raise ValueError("The number of counts does not match the population")
    if not isinstance(total, int):
        raise TypeError("Counts must be integers")
    if total < 0:
        raise ValueError("Counts must be non-negative")
    return [population[_bisect(ends, at)] for at in _sample(range(total), k)]


def choices(population, weights=None, *, cum_weights=None, k=1):
    n = len(population)
    if cum_weights is None:
        if weights is None:
            return [population[_floor(random() * n)] for _ in range(k)]
        if isinstance(weights, int):
            raise TypeError(f"The number of choices must be a keyword argument: k={weights!r}")
        cum_weights = []
        total = 0
        for weight in weights:
            total += weight
            cum_weights.append(total)
    elif weights is not None:
        raise TypeError("Cannot specify both weights and cumulative weights")
    if len(cum_weights) != n:
        raise ValueError("The number of weights does not match the population")
    total = cum_weights[-1] + 0.0
    if total <= 0.0:
        raise ValueError("Total of weights must be greater than zero")
    if total == float("inf") or total != total:
        raise ValueError("Total of weights must be finite")
    return [population[_bisect(cum_weights, random() * total, 0, n - 1)] for _ in range(k)]


def randbytes(n):
    return getrandbits(n * 8).to_bytes(n, "little")


def triangular(low=0.0, high=1.0, mode=None):
    u = random()
    if high == low:
        return low
    c = 0.5 if mode is None else (mode - low) / (high - low)
    if u > c:
        u, c = 1.0 - u, 1.0 - c
        low, high = high, low
    return low + (high - low) * _sqrt(u * c)


def normalvariate(mu=0.0, sigma=1.0):
    while True:
        u1 = random()
        u2 = 1.0 - random()
        z = 1.7155277699214135 * (u1 - 0.5) / u2
        if z * z / 4.0 <= -_log(u2):
            return mu + z * sigma


def gauss(mu=0.0, sigma=1.0):
    global _next_gauss
    z, _next_gauss = _next_gauss, None
    if z is None:
        angle = random() * 2.0 * _pi
        far = _sqrt(-2.0 * _log(1.0 - random()))
        z = _cos(angle) * far
        _next_gauss = _sin(angle) * far
    return mu + z * sigma


def lognormvariate(mu=0.0, sigma=1.0):
    return _exp(normalvariate(mu, sigma))


def expovariate(lambd=1.0):
    return -_log(1.0 - random()) / lambd


def paretovariate(alpha):
    return (1.0 - random()) ** (-1.0 / alpha)


def weibullvariate(alpha, beta):
    return alpha * (-_log(1.0 - random())) ** (1.0 / beta)


def binomialvariate(n=1, p=0.5):
    if n < 0:
        raise ValueError("n must be non-negative")
    if not 0.0 <= p <= 1.0:
        raise ValueError("p must be in the range 0.0 <= p <= 1.0")
    return sum(random() < p for _ in range(n))
