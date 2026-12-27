from itertools import islice, count, takewhile, cycle
def nat(n=0):
    while True: yield n; n += 1
def primes():
    seen = []
    for n in nat(2):
        if all(n % p for p in seen): seen.append(n); yield n
print(list(islice(primes(), 10)), list(takewhile(lambda x: x < 30, primes())), list(islice(count(5, 2), 3)), list(islice(cycle("ab"), 5))); log = []
def noisy(l):
    for x in l: log.append(x); yield x
print(any(x > 1 for x in noisy([1, 2, 3])), log); s = (x * x for x in nat()); print(next(s), next(s), next(s)); g = (x for x in range(3)); print(list(g), list(g)); evens = filter(lambda x: x % 2 == 0, nat()); print(next(evens), next(evens)); m = map(lambda x: x + 1, nat()); print(next(m), next(m)); z = zip(nat(), "ab"); print(list(z))
