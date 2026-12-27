import random
random.seed(42); print(random.random(), random.randint(1, 100), random.choice("abc"), random.uniform(1, 2), random.randrange(0, 100, 5))
l = list(range(10)); random.shuffle(l); print(l, random.sample(range(100), 5), random.choices([1, 2, 3], weights=[1, 0, 5], k=6), random.choices("ab", k=4), random.getrandbits(40))
random.seed("text"); print(random.random(), random.gauss(0, 1), random.gauss(0, 1), random.normalvariate(0, 1), random.triangular(1, 5, 2), round(random.expovariate(2), 12), random.betavariate if False else 0)
random.seed(1); a = [random.random() for _ in range(3)]; random.seed(1); print(a == [random.random() for _ in range(3)]); random.seed(3.5); print(random.random()); random.seed(-7); print(random.random()); random.seed(b"x"); print(random.random()); random.seed(10 ** 30); print(random.random(), random.sample([1, 2, 3], counts=[2, 1, 1], k=2), random.choices([1, 2], cum_weights=[1, 3], k=3))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: random.choice([])); t(lambda: random.randint(5, 1)); t(lambda: random.sample([1], 5)); t(lambda: random.sample({1, 2}, 1)); t(lambda: random.randrange(0)); t(lambda: random.choices([1, 2], weights=[1])); t(lambda: random.choices([1], weights=[0])); t(lambda: random.shuffle((1, 2))); t(lambda: random.randint(1.5, 2)); t(lambda: random.randrange(5, 5)); t(lambda: random.choice({1})); t(lambda: random.randint("a", 2)); t(lambda: random.randint(1))
print(0 <= random.random() < 1, random.uniform(5, 5), random.randint(3, 3), len(random.randbytes(3)), random.choice(range(5, 6)), random.sample([], 0))
