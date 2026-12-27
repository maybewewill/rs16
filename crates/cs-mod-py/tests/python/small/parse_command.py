def parse(line):
    out, word, quoted = [], "", False
    for c in line:
        if c == '"': quoted = not quoted
        elif c == " " and not quoted:
            if word: out.append(word)
            word = ""
        else: word += c
    return out + [word] if word else out
print(parse('say "hello world" now'), parse(""), parse("  a  b "), parse('kick "al" "too loud"')); cmd, *args = parse("slap bob 5"); print(cmd, args, int(args[1]) if args[1].isdigit() else 0)
