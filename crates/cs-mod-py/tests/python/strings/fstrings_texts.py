name, items, d = "Bob", [1, 2], {"k": "v", "n": {"x": 1}}
print(f"{name:10}| {name:>10}| {name:^10}| {name:_<10} {name:.2} {name:>5.1}|")
print(f"{items} {d} {d['k']} {d["n"]["x"]} {items[0]} {name.upper()}")
print(f"{'nested ' + f'{name}'} {', '.join(str(i) for i in items)}")
print(f"{name if name else 'nobody'} {len(items)} {(lambda x: x * 2)(4)}")
print(f"a{'b' 'c'}d" "e" f"{1}{2}")
print(f'''multi
{name}
line''')
print(rf"\d{name}\n", f"\t{name}\n".strip(), f"\x41\u00e9")
print(f"{name!r:>10}|{name!s:<6}|")
print(f"{'a' if 1 else 'b'}{'yes' if name == 'Bob' else 'no'}")
print(f"{ {'a': 1}['a'] } {[i for i in range(3)]} { {1, 1} }")
print(f"{'{'}{'}'} {'\n'.join(['a', 'b'])}")
print(f"{items!r:>10}" f"{str(items):>8}")
