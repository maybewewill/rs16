import copy
a = [1, [2, 3]]; b = list(a); c = a.copy(); d = copy.deepcopy(a); a[1].append(4); a.append(5); print(a, b, c, d)
def add(x, l=[]): l.append(x); return l
print(add(1), add(2)); print(add(3, [])); 
def change(l): l.append("in"); l = ["new"]; l.append("x"); return l
o = ["out"]; print(change(o), o)
