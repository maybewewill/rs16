def primes(n): s = [True] * (n + 1); s[:2] = [False] * 2; [s.__setitem__(slice(i * i, n + 1, i), [False] * len(range(i * i, n + 1, i))) for i in range(2, int(n ** 0.5) + 1) if s[i]]; return [i for i, p in enumerate(s) if p]
def factors(n): return [d for d in range(1, n + 1) if n % d == 0]
def digits(n): return [int(c) for c in str(abs(n))]
def collatz(n): return [n] + ([] if n == 1 else collatz(n // 2 if n % 2 == 0 else 3 * n + 1))
print(primes(50), factors(28), sum(digits(2 ** 100)), len(collatz(27)), [n for n in range(1, 500) if n == sum(d ** len(str(n)) for d in digits(n))], [n for n in range(2, 500) if sum(factors(n)[:-1]) == n], bin(2 ** 70)[-5:], 7 ** 77 % 1000, str(3 ** 200)[:10])
