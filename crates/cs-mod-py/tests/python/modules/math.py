import math
from math import floor, sqrt, pi
print(floor(2.7), floor(-2.1), math.ceil(2.1), math.trunc(-2.7), sqrt(16), round(pi, 6), round(math.e, 6), math.inf, -math.inf, math.nan != math.nan, round(math.tau, 5))
print(math.gcd(12, 18), math.lcm(4, 6), math.factorial(10), math.comb(5, 2), math.perm(5, 2), math.isqrt(17), math.prod([1, 2, 3, 4]), math.fsum([0.1] * 10), math.hypot(3, 4), math.dist((0, 0), (3, 4)), math.copysign(3, -0.0))
print(round(math.sin(1), 9), round(math.cos(1), 9), round(math.tan(1), 9), round(math.atan2(1, 2), 9), round(math.degrees(math.pi), 6), round(math.radians(180), 9), round(math.asin(1), 9), round(math.acos(0), 9), round(math.atan(1), 9))
print(round(math.exp(1), 9), math.log(1), math.log10(1000), math.log2(8), round(math.log(8, 2), 9), math.pow(2, 3), math.fabs(-2), math.fmod(-7, 3), math.modf(2.5), math.frexp(8.0), math.ldexp(0.5, 4))
print(math.isclose(0.1 + 0.2, 0.3), math.isclose(1, 1.1), math.isclose(1, 1.05, rel_tol=0.1), math.isinf(math.inf), math.isnan(math.nan), math.isfinite(1.0), math.floor(5), type(math.floor(2.0)), math.sumprod([1, 2], [3, 4]), math.cbrt(27), math.remainder(7, 4))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: math.sqrt(-1)); t(lambda: math.log(0)); t(lambda: math.sqrt("a")); t(lambda: math.factorial(-1)); t(lambda: math.exp(1000)); t(lambda: math.floor(math.inf)); t(lambda: math.foo); t(lambda: math.sqrt()); t(lambda: math.gcd(1.5)); t(lambda: math.acos(2)); t(lambda: math.floor("a")); t(lambda: math.comb(-1, 2))
print(math.log(10 ** 400) > 900, math.isqrt(10 ** 40), math.factorial(25), math.gcd(), math.gcd(-4, 6), math.ceil(-0.5), math.sinh(0), math.nextafter(1.0, 2.0) > 1, math.ulp(1.0))
