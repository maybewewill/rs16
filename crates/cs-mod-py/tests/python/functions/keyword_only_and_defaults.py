def menu(title, *items, exit_text="Exit", per_page=7, **extra): return title, items, exit_text, per_page, sorted(extra)
print(menu("a"), menu("a", 1, 2, per_page=3), menu("a", color="red", x=1)); opts = {"per_page": 1}; print(menu("t", **opts, exit_text="no"), menu(*["t", "i"], **opts), menu(title="only"))
def order(a, b=[], c={}): b.append(a); c[a] = len(b); return b, c
order(1); print(order(2)); 
def late(x, y=None): y = y or []; y.append(x); return y
late(1); print(late(2))
def kwonly(*, a, b=1): return a + b
print(kwonly(a=1)); 
for f in (lambda: kwonly(), lambda: kwonly(1), lambda: kwonly(a=1, c=2), lambda: menu(), lambda: menu("a", title="b")):
    try: f()
    except TypeError as e: print(e)
def ann(a: int, b: "str" = "x") -> None: "Doc."; return None
print(ann(1), ann.__doc__, ann.__name__, ann.__defaults__)
