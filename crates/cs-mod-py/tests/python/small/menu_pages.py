items = [f"item {i}" for i in range(1, 18)]; per = 7; pages = [items[i:i + per] for i in range(0, len(items), per)]
for n, page in enumerate(pages, 1): print(f"-- {n}/{len(pages)}", *(f"{i}. {t}" for i, t in enumerate(page, 1)), sep="\n" if n == 3 else " ")
print(len(pages), -(-len(items) // per), divmod(9, per))
