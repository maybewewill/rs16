print(0.1 + 0.2, 1 / 3, 1e10, 1e16, 1e15, 1e-5, 0.0001, 123456789.123, 1.0, 100.0, 1e100, -0.0, 2.5e-10, 5e-324, 1.7976931348623157e308)
print(7.5 // 2, -7.5 // 2, 7.5 % 2, -7.5 % 2, 2.0 ** 0.5, 4 ** 0.5, float("inf"), -float("inf"), float("nan"), float("1e3"), float(" 2.5 "), float("-.5"), 1.5.is_integer(), (2.0).is_integer(), 0.5.as_integer_ratio())
print(round(2.5), round(3.5), round(-2.5), round(2.675, 2), round(1234.5678, -2), round(1234, -2), round(0.5), round(1.5), round(1e20), type(round(2.0)).__name__, type(round(2.0, 0)).__name__, round(5.015, 2), round(-0.4))
nan = float("nan"); inf = float("inf"); print(nan == nan, nan != nan, inf > 10 ** 400, inf - inf, inf * 0, -inf < 0, [nan] == [nan], nan in [nan], max(1, inf), 1 / inf)
