def rgb(h): h = h.lstrip("#"); return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))
def hexa(r, g, b): return f"#{r:02X}{g:02x}{b:02x}"
print(rgb("#ff8000"), hexa(255, 128, 0), rgb(hexa(1, 2, 3)), [min(255, int(c * 1.5)) for c in rgb("804020")])
