name, n, x, l, d = "Bob", 42, 3.14159, [1, 2], {"k": "v"}
print(f"{name}", f"{name!r}", f"{n:5}|", f"{n:<5}|", f"{n:^6}|", f"{n:05}", f"{n:+}", f"{x:.2f}", f"{x:8.3f}|", f"{x:<8.1f}|", f"{n:b}", f"{n:x}", f"{n:#x}", f"{n:o}", f"{n:e}", f"{x:g}", f"{0.256:.1%}", f"{1234567:,}", f"{1234567.891:,.2f}", f"{1234567:_}")
print(f"{l[0]} {d['k']} {d["k"]} {name.upper()} {n + 1} {n if n > 5 else 0} {{braces}} {len(l)}", f"{n=}", f"{n = }", f"{name=!s}", f"{x=:.1f}", f"{'nested ' + f'{n}'}", f"{n:>{10}}", f"{x:{8}.{2}}", f"{name:*^{n // 4}}")
w = 7; print(f"[{name:>{w}}]", f"{'a':>3}{'b':<3}|", f"{None}", f"{True}", f"{l}", f"{d}", f"{(1, 2)}", f"{ {1: 2}[1] }", f"{lambda_ if False else 'x'}", f"""multi {n}
line""", f"{n!s:>5}", f"{name!r:>8}", rf"\d{n}", F"{n}")
