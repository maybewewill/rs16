from itertools import *
print(list(islice(count(), 3)), list(islice(count(5, 2), 3)), list(islice(count(0.5, 0.5), 3)), list(islice(cycle("ab"), 5)), list(repeat("x", 3)), list(chain([1], "ab", (2,))), list(chain.from_iterable([[1, 2], [3]])))
print(list(accumulate([1, 2, 3, 4])), list(accumulate([1, 2, 3], lambda a, b: a * b)), list(accumulate([1, 2], initial=10)), list(accumulate([3, 1, 4], max)), list(accumulate([])))
print(list(product("ab", [1, 2])), list(product([0, 1], repeat=2)), list(product()), list(product([1], [])))
print(list(permutations([1, 2, 3])), list(permutations("abc", 2)), list(permutations([1], 2)), len(list(permutations(range(5)))))
print(list(combinations([1, 2, 3], 2)), list(combinations("ab", 0)), list(combinations_with_replacement("ab", 2)), len(list(combinations(range(8), 3))))
print(list(takewhile(lambda x: x < 3, [1, 2, 3, 1])), list(dropwhile(lambda x: x < 3, [1, 2, 3, 1])), list(filterfalse(lambda x: x % 2, range(5))), list(starmap(pow, [(2, 3), (3, 2)])), list(compress("abcd", [1, 0, 1, 0])))
print([(k, list(g)) for k, g in groupby("aabbbca")], [(k, len(list(g))) for k, g in groupby([1, 3, 2, 4, 5], key=lambda x: x % 2)], [k for k, g in groupby("aab")])
print(list(zip_longest("abc", [1])), list(zip_longest("ab", [1, 2, 3], fillvalue="-")), list(pairwise([1, 2, 3])), list(pairwise([1])), list(batched("abcde", 2)))
a, b = tee([1, 2, 3]); print(next(a), list(b), list(a)); print(list(islice("abcdef", 2, None)), list(islice("abcdef", 1, 5, 2)), list(islice([1, 2], 0)))
it = iter(range(5)); print(list(islice(it, 2)), list(it))
def t(f):
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, "|", e)
t(lambda: islice([1], -1)); t(lambda: chain(5) and list(chain(5))); t(lambda: list(batched([1], 0))); t(lambda: cycle(5)); t(lambda: product(5))
