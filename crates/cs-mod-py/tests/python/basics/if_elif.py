def size(n):
    if n < 0: return "negative"
    elif n == 0: return "zero"
    elif n < 10:
        if n % 2: return "small odd"
        else: return "small even"
    else: return "big"
print([size(n) for n in (-1, 0, 3, 4, 10)]); x = 5; print("a" if x > 3 else "b" if x > 1 else "c"); 
if x: pass
else: print("never")
