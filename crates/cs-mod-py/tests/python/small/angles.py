def norm(a): return (a + 180) % 360 - 180
print([norm(a) for a in (0, 180, 181, -181, 360, 540, 90.5)], [round(x, 3) + 0.0 for x in (__import__("math").sin(0), __import__("math").cos(0))] if False else "")
def turn(a, b): return norm(b - a)
print(turn(170, -170), turn(-170, 170), turn(0, 90))
