a = b = [1]; b.append(2); print(a, b is a); x, y = 1, 2; x, y = y, x; print(x, y); (p, q), r = (1, 2), 3; print(p, q, r); [m, n] = "ab"; print(m, n); h, *t = [1, 2, 3]; *i, l = "xyz"; f, *g, k = range(5); print(h, t, i, l, f, g, k); *o, = (1, 2); print(o)
d = {}; d["a"], d["b"] = 1, 2; print(d); l = [0, 0]; i = 0; i, l[i] = 1, 9; print(i, l); a += [3]; print(a, b); s = "x"; s *= 3; s += "y"; print(s); n = 7; n //= 2; n **= 3; n %= 10; n <<= 2; n |= 1; n &= 0xF; n ^= 3; n >>= 1; print(n); z = 5; z /= 2; z -= 0.5; print(z)
for bad in ("a, b = 1, 2, 3", "a, b = [1]", "a, *b, c = [1]", "a, b = 5"):
    try:
        if bad == "a, b = 1, 2, 3": a, b = 1, 2, 3
        elif bad == "a, b = [1]": a, b = [1]
        elif bad == "a, b = 5": a, b = 5
        else: a, *b, c = [1]
    except (ValueError, TypeError) as e: print(type(e).__name__, e)
print((w := 5) + w, [v for u in range(4) if (v := u * u) > 1], w); q: int = 5; print(q)
