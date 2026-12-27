events = []
def every(n, f, times): events.append([n, n, f, times])
def tick(t):
    for e in events[:]:
        if t >= e[0]:
            e[2](t); e[0] += e[1]; e[3] -= 1
            if not e[3]: events.remove(e)
every(2, lambda t: print("two", t), 3); every(3, lambda t: print("three", t), 1)
for t in range(10): tick(t)
print(events)
