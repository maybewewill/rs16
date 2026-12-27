class A:
    def __repr__(self): return "A!"
class B:
    def __str__(self): return "b text"
    def __repr__(self): return "B?"
class C: pass
print(A(), str(A()), repr(A()), [A()], f"{A()}", f"{B()} {B()!r}", [B()], (B(),), {"k": B()}, {A(): 1}, "%s %r" % (B(), B()), "{} {!r}".format(B(), B()), repr(C()).startswith("<__main__.C object at 0x"), str(C) , repr(A), str(B().__str__())); 
class D:
    def __repr__(self): return 5
    def __str__(self): return None
class F:
    def __format__(self, spec): return f"<{spec}>"
for f in (lambda: repr(D()), lambda: str(D()), lambda: f"{F():abc} {F()}", lambda: format(F(), "x"), lambda: f"{C():>5}"):
    try: print(f())
    except TypeError as e: print(e)
