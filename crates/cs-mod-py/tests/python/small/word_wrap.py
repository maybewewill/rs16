def wrap(text, w):
    lines = [""]
    for word in text.split():
        if lines[-1] and len(lines[-1]) + 1 + len(word) > w: lines.append(word)
        else: lines[-1] += (" " if lines[-1] else "") + word
    return lines
for l in wrap("the quick brown fox jumps over the lazy dog", 12): print(f"|{l:^12}|")
