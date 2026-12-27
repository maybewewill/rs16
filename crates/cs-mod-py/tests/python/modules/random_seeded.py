import random
random.seed(42); print([random.randint(1, 100) for _ in range(5)], random.random(), random.choice("abc"), random.choices([1, 2, 3], k=4), random.sample(range(10), 4), round(random.uniform(1, 2), 9), random.randrange(0, 10, 2)); l = [1, 2, 3, 4, 5]; random.shuffle(l); print(l, random.choices("ab", weights=[1, 9], k=6), random.getrandbits(8), random.randrange(5), round(random.gauss(0, 1), 8), round(random.triangular(0, 10, 5), 8), random.sample(["a", "b", "c"], 3)); random.seed("text"); print(random.randint(0, 9), random.random()); random.seed(1.5); print(random.random())
s = random.getstate() if False else None
for f in (lambda: random.choice([]), lambda: random.randint(5, 1), lambda: random.sample([1], 2), lambda: random.randrange(0), lambda: random.choices([], k=1)):
    try: f()
    except Exception as e: print(type(e).__name__, e)
