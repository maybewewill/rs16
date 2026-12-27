def pack(s):
    out = ""; i = 0
    while i < len(s):
        j = i
        while j < len(s) and s[j] == s[i]: j += 1
        out += f"{j - i}{s[i]}"; i = j
    return out
def unpack(s):
    out = n = ""
    for c in s:
        if c.isdigit(): n += c
        else: out += c * int(n); n = ""
    return out
print(pack("aaabccd"), unpack(pack("aaabccd")), pack(""), unpack("12x"))
