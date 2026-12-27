"""The module `textwrap`."""


def _split(text, width):
    """The words, and behind each hyphen a word may be cut."""
    words = []
    for word in text.split(" "):
        start = 0
        for at in range(1, len(word) - 1):
            if word[at] == "-" and word[at - 1].isalpha() and word[at + 1].isalpha() and at - start > 1:
                words.append((word[start:at + 1], False))
                start = at + 1
        words.append((word[start:], True))
    return words


def wrap(text, width=70, *, initial_indent="", subsequent_indent="", max_lines=None,
         placeholder=" [...]", break_long_words=True):
    if width <= 0:
        raise ValueError(f"invalid width {width!r} (must be > 0)")
    text = text.expandtabs()
    for sign in "\n\r\v\f":
        text = text.replace(sign, " ")
    pieces = [piece for piece in _split(text, width)]
    lines = []
    line = initial_indent
    empty = True
    # Spaces that come before the next word if it is on the same line.
    space = ""
    first = True
    for word, ends in pieces:
        if word:
            keep = space if not empty or first and not lines else ""
            if len(line) + len(keep) + len(word) > width and not empty:
                lines.append(line)
                line, empty, keep = subsequent_indent, True, ""
            while break_long_words and len(line) + len(keep) + len(word) > width:
                room = max(width - len(line) - len(keep), 1)
                lines.append(line + keep + word[:room])
                word, line, keep = word[room:], subsequent_indent, ""
            line += keep + word
            empty = not word and empty
            space = ""
            first = False
        if ends:
            space += " "
    if not empty:
        lines.append(line)
    if max_lines is not None and len(lines) > max_lines:
        lines = lines[:max_lines]
        last = lines.pop()
        indent = subsequent_indent if lines else initial_indent
        words = last[len(indent):].split(" ")
        while words and len(indent + " ".join(words) + placeholder) > width:
            words.pop()
        if words:
            lines.append(indent + " ".join(words) + placeholder)
        elif lines and len(lines[-1]) + len(placeholder) <= width:
            lines[-1] += placeholder
        else:
            lines.append(indent + placeholder.lstrip())
    return lines


def fill(text, width=70, **kwargs):
    return "\n".join(wrap(text, width, **kwargs))


def shorten(text, width, **kwargs):
    return fill(" ".join(text.strip().split()), width, max_lines=1, **kwargs)


def dedent(text):
    lines = text.split("\n")
    margin = None
    for at, line in enumerate(lines):
        bare = line.lstrip(" \t")
        if not bare:
            lines[at] = ""
            continue
        indent = line[:len(line) - len(bare)]
        if margin is None:
            margin = indent
        else:
            same = 0
            while same < min(len(margin), len(indent)) and margin[same] == indent[same]:
                same += 1
            margin = margin[:same]
    if margin:
        lines = [line[len(margin):] for line in lines]
    return "\n".join(lines)


def indent(text, prefix, predicate=None):
    if predicate is None:
        predicate = str.strip
    return "".join([prefix + line if predicate(line) else line for line in text.splitlines(True)])
