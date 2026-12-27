print("a", "b", sep="-", end="!\n"); print(); print(None, True, 1.0, [1, "a"], sep=" | ")
print("no newline", end=""); print(" ... joined"); print(*range(5), sep=", "); print(*"abc"); print("tab\tand\\slash", 'quote"s', "it's")
print("""several
lines"""); print("a" "b" 'c'); print(r"raw\n", b"bytes\x00", "\x41\u00e9\U0001F600")
