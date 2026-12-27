count = 0

def bump():
    count += 1

try:
    bump()
except UnboundLocalError as e:
    print(type(e).__name__, e)
print(count)

def show():
    print(count)
    count = 5

try:
    show()
except UnboundLocalError as e:
    print(type(e).__name__, e)

def fine():
    global count
    count += 1
    return count

print(fine(), fine(), count)
