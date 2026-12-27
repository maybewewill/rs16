# Ranges at the end of 64 bits.
m, M = -(2**63), 2**63 - 1


def try_it(name, f):
    try:
        print(name, f())
    except (OverflowError, IndexError, ValueError) as e:
        print(name, type(e).__name__)


big = range(m, M)
try_it("len", lambda: len(big))
try_it("len 2", lambda: len(range(0, M)))
try_it("len 3", lambda: len(range(m, 0)))
try_it("len 4", lambda: len(range(m, M, 2)))
try_it("len 5", lambda: len(range(M, m, -1)))
try_it("first", lambda: big[0])
try_it("some", lambda: range(0, M)[M - 1])
try_it("last", lambda: range(0, M)[-1])
try_it("out", lambda: range(0, M)[M])
try_it("in", lambda: (M - 1 in big, M in big, m in big))
try_it("bool", lambda: (bool(big), bool(range(M, M))))
r = range(10)
try_it("slice", lambda: (r[2:8:3], r[::-1], r[5:2], r[-3:], r[:-20], r[20:]))
try_it("slice 2", lambda: (r[::3][::2], r[::-2][1:], list(r[::-3])))
try_it("slice 3", lambda: (range(0, M)[M - 5 :], range(0, M)[-5:]))
try_it("slice 4", lambda: range(M - 10, M)[::4])
print(range(M - 3, M)[2], range(m, m + 3)[-1], list(range(M - 2, M)), list(range(m + 2, m, -1)))
