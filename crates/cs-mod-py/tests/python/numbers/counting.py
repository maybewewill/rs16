def is_prime(n):
    if n < 2: return False
    for d in range(2, int(n ** 0.5) + 1):
        if n % d == 0: return False
    return True
print([n for n in range(50) if is_prime(n)])
def gcd(a, b):
    while b: a, b = b, a % b
    return a
print(gcd(48, 18), gcd(17, 5)); print(sum(int(c) for c in str(2 ** 64)), int(str(123)[::-1]), [int(d) for d in "9075"])
def to_base(n, b):
    digits = "0123456789abcdef"; out = ""
    while n: n, r = divmod(n, b); out = digits[r] + out
    return out or "0"
print(to_base(255, 2), to_base(255, 16), to_base(0, 5), to_base(100, 7))
