d = {"a": 1, "b": {"c": [1, 2]}}; n = 3; print(f"{d["a"]} {d["b"]["c"][1]} {", ".join(str(i) for i in range(n))}", f'{d['a']}', f"{'\n'.join(['x', 'y'])}", f"{f"{f"{n}"}"}", f"{n!r:>4}|{n:{n}}|{n:0{n}}", f"{(lambda x: x * 2)(n)}", f"{ {k: v for k, v in [(1, 2)]} }", f"{n:>{n + 2}}", f"{n if n > 2 else 'small'}", f"{n = !r}", f"{n=}", f"{ n = :>4}", rf"\d{n}", f"{n:%}", f"""{
    n
    + 1}""", f"{'{'}{'}'}", f"{{{n}}}", f"{n}" + "{n}", f"{d['a']:03}", f"{'x':-^{n * 2}}", F"{n}", f"{n,}", f"{n:d}{n:s}" if False else "")
