try: assert 1 == 2
except AssertionError as e: print(repr(e))
try: assert 1 == 2, f"not {1}"
except AssertionError as e: print(repr(e), e)
assert True, "never"
try: assert [], [1]
except AssertionError as e: print(e.args)
def gen(): yield 1; return "r"
g = gen(); next(g)
try: next(g)
except StopIteration as e: print(e.value, repr(e))
def bad(): yield 1; raise StopIteration
try: list(bad())
except RuntimeError as e: print(e)
for c in (Exception, ValueError, KeyError, IndexError, LookupError, ArithmeticError, ZeroDivisionError, OverflowError, RuntimeError, NotImplementedError, RecursionError, StopIteration, AttributeError, NameError, UnboundLocalError, TypeError, OSError, TimeoutError, FileNotFoundError, ImportError, ModuleNotFoundError, UnicodeError, MemoryError, AssertionError, EOFError, KeyboardInterrupt, SystemExit, GeneratorExit): print(c.__name__, c.__mro__[1].__name__, end="; ")
print()
