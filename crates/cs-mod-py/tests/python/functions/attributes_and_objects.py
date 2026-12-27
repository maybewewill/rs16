def f(x, y=1):
    """Doc text."""
    f.calls += 1; return x
f.calls = 0; f(1); f(2); print(f.calls, f.__name__, f.__doc__, f.__defaults__, callable(f), callable(5), f.__qualname__, f.__dict__, type(f).__name__, hasattr(f, "calls"), hasattr(f, "zz"), f.__module__)
table = {"+": lambda a, b: a + b, "-": lambda a, b: a - b, "max": max}; print(table["+"](1, 2), table["max"](3, 4), [op(5, 3) for op in table.values()]); 
def compose(*fs):
    def run(x):
        for f in fs: x = f(x)
        return x
    return run
print(compose(str.strip, str.upper, len)("  ab "), list(map(compose(int, abs), ["-5", "3"]))); g = f; g.new = 5; print(f.new, g is f, f == g, (lambda: 0).__name__); apply = lambda f, *a, **k: f(*a, **k); print(apply(sorted, [2, 1], reverse=True), apply(dict, a=1))
