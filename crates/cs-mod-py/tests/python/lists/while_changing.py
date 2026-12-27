l = [1, 2, 3, 4, 5, 6]
for x in l[:]:
    if x % 2: l.remove(x)
print(l); l = [1, 2, 3, 4]
for x in l:
    if x == 2: l.remove(x)
    print(x, end=" ")
print(l); l = [1, 2]
for x in l:
    if len(l) < 6: l.append(x * 10)
print(l); l = [1, 2, 3]
for i in range(len(l)): l[i] *= 2
print(l); 
while l: print(l.pop(), end=" ")
print(l)
