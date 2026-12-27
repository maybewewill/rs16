"""The module `string`."""

ascii_lowercase = "abcdefghijklmnopqrstuvwxyz"
ascii_uppercase = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
ascii_letters = ascii_lowercase + ascii_uppercase
digits = "0123456789"
hexdigits = digits + "abcdef" + "ABCDEF"
octdigits = "01234567"
punctuation = r"""!"#$%&'()*+,-./:;<=>?@[\]^_`{|}~"""
whitespace = " \t\n\r\v\f"
printable = digits + ascii_letters + punctuation + whitespace


def capwords(s, sep=None):
    return (sep or " ").join(map(str.capitalize, s.split(sep)))


class Template:
    """A text with `$name` and `${name}` in it."""

    delimiter = "$"

    def __init__(self, template):
        self.template = template

    def _fill(self, values, safe):
        text = self.template
        out = []
        at = 0
        while True:
            sign = text.find("$", at)
            if sign < 0:
                out.append(text[at:])
                return "".join(out)
            out.append(text[at:sign])
            at = sign + 1
            if text[at:at + 1] == "$":
                out.append("$")
                at += 1
                continue
            braced = text[at:at + 1] == "{"
            start = end = at + braced
            while end < len(text) and (text[end] == "_" or text[end].isascii() and
                                       (text[end].isalpha() or end > start and text[end].isdigit())):
                end += 1
            name = text[start:end]
            if not name or braced and text[end:end + 1] != "}":
                if safe:
                    out.append("$")
                    continue
                before = text[:sign]
                line = before.count("\n") + 1
                col = sign - before.rfind("\n")
                raise ValueError(f"Invalid placeholder in string: line {line}, col {col}")
            at = end + braced
            if safe and name not in values:
                out.append(text[sign:at])
            else:
                out.append(str(values[name]))

    def substitute(self, mapping={}, /, **kws):
        return self._fill({**mapping, **kws} if kws else mapping, False)

    def safe_substitute(self, mapping={}, /, **kws):
        return self._fill({**mapping, **kws} if kws else mapping, True)

    def get_identifiers(self):
        names = []

        class Names:
            def __getitem__(self, name):
                if name not in names:
                    names.append(name)
                return ""

        self._fill(Names(), False)
        return names


class Formatter:
    def format(self, format_string, /, *args, **kwargs):
        return format_string.format(*args, **kwargs)

    def vformat(self, format_string, args, kwargs):
        return format_string.format(*args, **kwargs)
