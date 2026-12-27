class A:
    def __init__(self): self.__x = 1; self._y = 2; self.__z__ = 3
    def get(self): return self.__x
    def __hidden(self): return "h"
    def call(self): return self.__hidden()
a = A(); print(a.get(), a.call(), sorted(vars(a)), a._A__x)
class B(A):
    def __init__(self): super().__init__(); self.__x = 5
b = B(); print(b.get(), sorted(vars(b)))
try:
    a.__x
except AttributeError as e:
    print(e)
class Outer:
    class Inner:
        v = 3
        def who(self): return type(self).__qualname__
    def make(self): return self.Inner()
print(Outer.Inner.v, Outer().make().who(), Outer.Inner().who())
def f():
    class Local: pass
    return Local
print(f().__qualname__, f() is f())
