print("a\tb\\n\x41\u0041\U00000041\101\0".encode())
print(r"a\n", "a\
b", 'single "double"', "it's", """triple "quoted" text""", '''a
b''')
print("x", "a" "b" 'c', ("one "
      "two"))
print(repr("\r\n\a\b\f\v"), repr("\x7f\x80\xa0\xad"), repr("日本語 🎉"), ascii("日é🎉"), len("🎉"), "🎉"[0])
print(ord("a"), chr(97), chr(0x1F389), ord("🎉"), "\u00e9" == "é")
for c in "aé🎉":
    print(c, ord(c), end=" ")
print()
print("%s|%s" % ("é".ljust(3), "🎉".rjust(3)), "日本"[::-1], "日本".find("本"), "aé".upper())
