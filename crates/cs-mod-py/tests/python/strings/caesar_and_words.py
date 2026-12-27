def caesar(text, k):
    out = []
    for c in text:
        if c.isalpha():
            base = ord("A") if c.isupper() else ord("a")
            out.append(chr((ord(c) - base + k) % 26 + base))
        else: out.append(c)
    return "".join(out)
e = caesar("Hello, World!", 3); print(e, caesar(e, -3))
text = "the cat and the dog and the bird"; words = {}
for w in text.split(): words[w] = words.get(w, 0) + 1
print(words, sorted(words.items(), key=lambda p: (-p[1], p[0]))[:2], max(words, key=words.get), " ".join(w.capitalize() for w in text.split()), text.split()[::-1])
def palindrome(s): s = "".join(c.lower() for c in s if c.isalnum()); return s == s[::-1]
print(palindrome("A man, a plan, a canal: Panama"), palindrome("no")); print("".join(sorted("listen")) == "".join(sorted("silent")))
