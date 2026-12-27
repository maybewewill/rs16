import math
print(math.pi, math.e, math.tau, math.sqrt(2), math.floor(2.7), math.ceil(-2.7), math.pow(2, 3), math.fabs(-1), round(math.sin(1), 12), round(math.cos(1), 12), round(math.tan(1), 12), round(math.atan2(1, 2), 12), round(math.asin(1), 12), round(math.log(10), 12), round(math.exp(1), 12), math.remainder(7, 4), math.ulp(1.0), math.nextafter(1, 2), math.sumprod([1, 2], [3, 4]), math.isfinite(1), round(math.sinh(1), 12), round(math.log1p(1), 12), math.comb(10, 3), math.gcd(), math.lcm(2, 3, 4), math.dist((0, 0), (3, 4)), math.ldexp(1.5, 3), math.expm1(0), math.floor(10 ** 20 + 0.5), math.degrees(1) > 57)
for f in (lambda: math.sqrt(-1), lambda: math.log(0), lambda: math.floor(math.inf), lambda: math.floor(math.nan), lambda: math.factorial(-1), lambda: math.sqrt("a"), lambda: math.exp(1000), lambda: math.acos(2), lambda: math.factorial(1.5), lambda: math.nothing):
    try: print(f())
    except Exception as e: print(type(e).__name__, e)
