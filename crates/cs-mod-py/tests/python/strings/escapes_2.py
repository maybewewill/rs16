print("a\nb", "a\\nb", 'a\'b', "\"", "\t|", "\x41", "\u0041", "\101", "\0" == "\x00", len("\0"), repr("a\nb\t\\\x00\x1f\x7f\xe9'"), repr('"'), repr("'"), repr("'\""), "line \
joined", r"\n", len(r"\n"), "\a\b" == "\x07\x08")
print(repr("é ü 日本 😀"), ascii("é日😀"), len("日本"), len("😀"), "😀"[0], "é".encode(), "日".encode("utf-8"), b"\xc3\xa9".decode(), "ß".upper(), "İ".lower() == "i̇", "ǆ".title(), "é" == "e\u0301")
