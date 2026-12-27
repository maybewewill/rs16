"""The module `itertools`."""


def _whole(value, least, why):
    if value is not None and (not isinstance(value, int) or value < least):
        raise ValueError(why)
    return value


def count(start=0, step=1):
    if not isinstance(start, (int, float)) or not isinstance(step, (int, float)):
        raise TypeError("a number is required")
    return _count(start, step)


def _count(value, step):
    while True:
        yield value
        value += step


def cycle(iterable, /):
    return _cycle(iter(iterable))


def _cycle(items):
    kept = []
    for item in items:
        yield item
        kept.append(item)
    while kept:
        yield from kept


def repeat(object, times=None):
    return _repeat(object, times)


def _repeat(object, times):
    if times is None:
        while True:
            yield object
    for _ in range(times):
        yield object


def accumulate(iterable, func=None, *, initial=None):
    return _accumulate(iter(iterable), func, initial)


def _accumulate(items, func, total):
    if total is None:
        for total in items:
            break
        else:
            return
    yield total
    for item in items:
        total = total + item if func is None else func(total, item)
        yield total


def batched(iterable, n, *, strict=False):
    if n < 1:
        raise ValueError("n must be at least one")
    return _batched(iter(iterable), n, strict)


def _batched(items, n, strict):
    while True:
        batch = tuple(islice(items, n))
        if not batch:
            return
        if strict and len(batch) != n:
            raise ValueError("batched(): incomplete batch")
        yield batch


def chain(*iterables):
    return _chain(iterables)


def _chain(iterables):
    for one in iterables:
        yield from one


chain.from_iterable = _chain


def compress(data, selectors):
    return _compress(iter(data), iter(selectors))


def _compress(data, selectors):
    for item, wanted in zip(data, selectors):
        if wanted:
            yield item


def dropwhile(predicate, iterable, /):
    return _dropwhile(predicate, iter(iterable))


def _dropwhile(predicate, items):
    for item in items:
        if not predicate(item):
            yield item
            break
    yield from items


def takewhile(predicate, iterable, /):
    return _takewhile(predicate, iter(iterable))


def _takewhile(predicate, items):
    for item in items:
        if not predicate(item):
            return
        yield item


def filterfalse(function, iterable, /):
    return _filterfalse(function, iter(iterable))


def _filterfalse(function, items):
    for item in items:
        if not (item if function is None else function(item)):
            yield item


def starmap(function, iterable, /):
    return _starmap(function, iter(iterable))


def _starmap(function, items):
    for args in items:
        yield function(*args)


def groupby(iterable, key=None):
    return _groupby(iter(iterable), key)


def _groupby(items, key):
    # `state`: the item that is next, its key, and the number of its group.
    end = object()

    def take():
        for item in items:
            here = item if key is None else key(item)
            if not state or not (state[1] is here or state[1] == here):
                state[:] = [item, here, state[2] + 1 if state else 1]
            else:
                state[0] = item
            return
        state[:] = [end, end, 0]

    def group(number):
        while state[2] == number:
            item = state[0]
            take()
            yield item

    state = []
    take()
    while state[0] is not end:
        number = state[2]
        yield state[1], group(number)
        while state[2] == number:
            take()


def islice(iterable, start, *rest):
    if len(rest) > 2:
        raise TypeError(f"islice expected at most 4 arguments, got {len(rest) + 2}")
    if rest:
        stop, step = rest[0], rest[1] if len(rest) == 2 else None
        why = "Indices for islice() must be None or an integer: 0 <= x <= sys.maxsize."
        _whole(start, 0, why)
    else:
        start, stop, step = 0, start, None
        why = "Stop argument for islice() must be None or an integer: 0 <= x <= sys.maxsize."
    _whole(stop, 0, why)
    _whole(step, 1, "Step for islice() must be a positive integer or None.")
    return _islice(iter(iterable), start or 0, stop, step or 1)


def _islice(items, start, stop, step):
    if stop is not None and start >= stop:
        for _ in range(min(start, stop)):
            for _ in items:
                break
        return
    at = 0
    wanted = start
    for item in items:
        if at == wanted:
            yield item
            wanted += step
        at += 1
        if at == stop:
            return


def pairwise(iterable, /):
    return _pairwise(iter(iterable))


def _pairwise(items):
    for before in items:
        break
    else:
        return
    for item in items:
        yield before, item
        before = item


def tee(iterable, n=2, /):
    if n < 0:
        raise ValueError("n must be >= 0")
    items = iter(iterable)
    # One list of all that some of them have not seen yet, and how many are gone from its front.
    kept = []
    gone = [0]
    places = [0] * n

    def one(me):
        while True:
            if places[me] - gone[0] == len(kept):
                for item in items:
                    kept.append(item)
                    break
                else:
                    places[me] = float("inf")
                    return
            item = kept[places[me] - gone[0]]
            places[me] += 1
            while kept and min(places) > gone[0]:
                kept.pop(0)
                gone[0] += 1
            yield item

    return tuple([one(me) for me in range(n)])


def zip_longest(*iterables, fillvalue=None):
    return _zip_longest([iter(one) for one in iterables], fillvalue)


def _zip_longest(rows, fillvalue):
    left = len(rows)
    while left:
        out = []
        for at, row in enumerate(rows):
            value = fillvalue
            if row is not None:
                for value in row:
                    break
                else:
                    rows[at] = None
                    left -= 1
                    if not left:
                        return
            out.append(value)
        yield tuple(out)


def product(*iterables, repeat=1):
    if repeat < 0:
        raise ValueError("repeat argument cannot be negative")
    return _product([tuple(one) for one in iterables] * repeat)


def _product(pools):
    sizes = [len(pool) for pool in pools]
    if 0 in sizes:
        return
    places = [0] * len(pools)
    row = [pool[0] for pool in pools]
    while True:
        yield tuple(row)
        for at in reversed(range(len(pools))):
            places[at] += 1
            if places[at] < sizes[at]:
                row[at] = pools[at][places[at]]
                break
            places[at] = 0
            row[at] = pools[at][0]
        else:
            return


def permutations(iterable, r=None):
    pool = tuple(iterable)
    if r is not None and not isinstance(r, int):
        raise TypeError("Expected int as r")
    if r is not None and r < 0:
        raise ValueError("r must be non-negative")
    return _permutations(pool, len(pool) if r is None else r)


def _permutations(pool, r):
    n = len(pool)
    if r > n:
        return
    # The places taken now, and for each position the ones it may still take.
    row = list(range(r))
    yield tuple([pool[at] for at in row])
    while True:
        for at in reversed(range(r)):
            before = row[:at]
            for place in range(row[at] + 1, n):
                if place not in before:
                    break
            else:
                continue
            row[at] = place
            free = [one for one in range(n) if one not in before and one != place]
            row[at + 1:] = free[:r - at - 1]
            yield tuple([pool[at] for at in row])
            break
        else:
            return


def combinations(iterable, r):
    pool = tuple(iterable)
    if r < 0:
        raise ValueError("r must be non-negative")
    return _combinations(pool, r)


def _combinations(pool, r):
    n = len(pool)
    if r > n:
        return
    row = list(range(r))
    yield tuple([pool[at] for at in row])
    while True:
        for at in reversed(range(r)):
            if row[at] < n - r + at:
                break
        else:
            return
        first = row[at] + 1
        row[at:] = range(first, first + r - at)
        yield tuple([pool[at] for at in row])


def combinations_with_replacement(iterable, r):
    pool = tuple(iterable)
    if r < 0:
        raise ValueError("r must be non-negative")
    return _with_replacement(pool, r)


def _with_replacement(pool, r):
    n = len(pool)
    if not n and r:
        return
    row = [0] * r
    yield tuple([pool[at] for at in row])
    while True:
        for at in reversed(range(r)):
            if row[at] != n - 1:
                break
        else:
            return
        row[at:] = [row[at] + 1] * (r - at)
        yield tuple([pool[at] for at in row])
