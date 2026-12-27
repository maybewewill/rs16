class Node:
    def __init__(self, v, next=None): self.v, self.next = v, next
class List:
    def __init__(self, *vs):
        self.head = None
        for v in reversed(vs): self.head = Node(v, self.head)
    def __iter__(self):
        n = self.head
        while n: yield n.v; n = n.next
    def flip(self):
        last = None; n = self.head
        while n: n.next, last, n = last, n, n.next
        self.head = last; return self
    def __repr__(self): return " -> ".join(map(str, self)) or "empty"
l = List(1, 2, 3); print(l, list(l), l.flip(), List(), sum(l), 2 in l)
class Tree:
    def __init__(self): self.root = None
    def add(self, k):
        def go(n): 
            if n is None: return [k, None, None]
            i = 1 if k < n[0] else 2; n[i] = go(n[i]); return n
        self.root = go(self.root); return self
    def walk(self, n="root"):
        n = self.root if n == "root" else n
        if n: yield from self.walk(n[1]); yield n[0]; yield from self.walk(n[2])
    def height(self, n): return 0 if n is None else 1 + max(self.height(n[1]), self.height(n[2]))
t = Tree()
for k in [5, 2, 8, 1, 9, 3]: t.add(k)
print(list(t.walk()), t.height(t.root))
class Stack:
    def __init__(self): self._l = []
    def push(self, x): self._l.append(x); return self
    def pop(self):
        if not self._l: raise IndexError("empty stack")
        return self._l.pop()
s = Stack().push(1).push(2); print(s.pop(), s.pop()); 
try: s.pop()
except IndexError as e: print(e)
