def collatz(n):
    steps = 0
    while n != 1: n = n // 2 if n % 2 == 0 else 3 * n + 1; steps += 1
    return steps
print([collatz(n) for n in range(1, 12)], collatz(27))
def fib(n, memo={}):
    if n < 2: return n
    if n not in memo: memo[n] = fib(n - 1) + fib(n - 2)
    return memo[n]
print([fib(n) for n in range(15)], fib(90), fib(150)); a, b = 0, 1
while b < 100: print(b, end=" "); a, b = b, a + b
print()
