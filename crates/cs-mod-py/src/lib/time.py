"""The module `time`."""

from _native import local as _local, monotonic, strftime as _write, time, zone_name as _zone_name

__all__ = ["time", "time_ns", "monotonic", "monotonic_ns", "perf_counter", "perf_counter_ns",
           "process_time", "sleep", "localtime", "gmtime", "mktime", "strftime", "strptime",
           "asctime", "ctime", "struct_time"]

_DAYS = ("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
_MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September",
           "October", "November", "December")
_BEFORE = (0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334)


def _leap(year):
    return year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)


def _day_number(year, month, day):
    """The number of a day; the first day of the year 1 is 1."""
    before = year - 1
    number = before * 365 + before // 4 - before // 100 + before // 400
    return number + _BEFORE[month - 1] + (month > 2 and _leap(year)) + day


def _date_of(number):
    """Year, month and day of the number of a day."""
    rest = number - 1
    n400, rest = divmod(rest, 146097)
    n100, rest = divmod(rest, 36524)
    n4, rest = divmod(rest, 1461)
    n1, rest = divmod(rest, 365)
    year = n400 * 400 + n100 * 100 + n4 * 4 + n1 + 1
    if n1 == 4 or n100 == 4:
        return year - 1, 12, 31
    month = 12
    while True:
        first = _BEFORE[month - 1] + (month > 2 and _leap(year))
        if rest >= first:
            return year, month, rest - first + 1
        month -= 1


_EPOCH = _day_number(1970, 1, 1)


def _seconds(year, month, day, hour=0, minute=0, second=0):
    """The seconds since 1970 of a time without a zone."""
    return ((_day_number(year, month, day) - _EPOCH) * 24 + hour) * 3600 + minute * 60 + second


def _offset(seconds):
    """How many seconds the clocks of this computer are ahead of UTC then."""
    parts = _local(seconds)
    return _seconds(*parts[:6]) - seconds


class struct_time(tuple):
    __slots__ = ()
    _names = ("tm_year", "tm_mon", "tm_mday", "tm_hour", "tm_min", "tm_sec", "tm_wday", "tm_yday",
              "tm_isdst")
    __match_args__ = _names
    n_fields = 11
    n_sequence_fields = 9

    def __new__(cls, sequence):
        sequence = tuple(sequence)
        if len(sequence) < 9:
            raise TypeError("time.struct_time() takes an at least 9-sequence "
                            f"({len(sequence)}-sequence given)")
        return tuple.__new__(cls, sequence[:9])

    tm_year = property(lambda self: self[0])
    tm_mon = property(lambda self: self[1])
    tm_mday = property(lambda self: self[2])
    tm_hour = property(lambda self: self[3])
    tm_min = property(lambda self: self[4])
    tm_sec = property(lambda self: self[5])
    tm_wday = property(lambda self: self[6])
    tm_yday = property(lambda self: self[7])
    tm_isdst = property(lambda self: self[8])

    @property
    def tm_gmtoff(self):
        seconds = mktime(self)
        return _offset(int(seconds)) if self[8] >= 0 else None

    @property
    def tm_zone(self):
        return _zone_name()

    def __repr__(self):
        parts = [f"{name}={value}" for name, value in zip(self._names, self)]
        return f"time.struct_time({', '.join(parts)})"


def _at(seconds):
    if seconds is None:
        return int(time() // 1)
    if isinstance(seconds, float):
        if seconds != seconds or seconds in (float("inf"), float("-inf")):
            raise ValueError("Invalid value NaN (not a number)" if seconds != seconds else
                             "cannot convert float infinity to integer")
        return int(seconds // 1)
    if not isinstance(seconds, int):
        raise TypeError(f"'{type(seconds).__name__}' object cannot be interpreted as an integer")
    return seconds


def _struct(seconds, dst):
    days, rest = divmod(seconds, 86400)
    if not -719162 <= days <= 2932896:
        raise OverflowError("timestamp out of range for platform time_t")
    year, month, day = _date_of(days + _EPOCH)
    yearday = days + _EPOCH - _day_number(year, 1, 1) + 1
    return struct_time((year, month, day, rest // 3600, rest // 60 % 60, rest % 60,
                        (days + 3) % 7, yearday, dst))


def gmtime(seconds=None):
    return _struct(_at(seconds), 0)


def localtime(seconds=None):
    seconds = _at(seconds)
    if _local(seconds) is None:
        raise OverflowError("timestamp out of range for platform time_t")
    here = _offset(seconds)
    found = _struct(seconds + here, 0)
    winter, summer = _offset(_seconds(found[0], 1, 1)), _offset(_seconds(found[0], 7, 1))
    if here > min(winter, summer):
        found = struct_time((*found[:8], 1))
    return found


def mktime(t):
    if not isinstance(t, tuple):
        raise TypeError("Tuple or struct_time argument required")
    if len(t) != 9:
        raise TypeError("mktime(): illegal time tuple argument")
    year, month, day, hour, minute, second = t[:6]
    more, month = divmod(month - 1, 12)
    seconds = _seconds(year + more, month + 1, 1, hour, minute, second) + (day - 1) * 86400
    guess = seconds - _offset(seconds)
    return float(seconds - _offset(guess))


def _zone(offset):
    sign = "-" if offset < 0 else "+"
    offset = abs(offset)
    return f"{sign}{offset // 3600:02}{offset // 60 % 60:02}"


def strftime(format, t=None):
    if not isinstance(format, str):
        raise TypeError(f"strftime() argument 1 must be str, not {type(format).__name__}")
    if t is None:
        t = localtime()
    elif not isinstance(t, tuple):
        raise TypeError("Tuple or struct_time argument required")
    elif len(t) != 9:
        raise TypeError("strftime(): illegal time tuple argument")
    if not 0 <= t[1] <= 12:
        raise ValueError("month out of range")
    if not 0 <= t[2] <= 31:
        raise ValueError("day of month out of range")
    if not 0 <= t[3] <= 23:
        raise ValueError("hour out of range")
    if not 0 <= t[4] <= 59:
        raise ValueError("minute out of range")
    if not 0 <= t[5] <= 61:
        raise ValueError("seconds out of range")
    if not 0 <= t[7] <= 366:
        raise ValueError("day of year out of range")
    year, month, day = t[0], t[1] or 1, t[2] or 1
    if "%z" in format or "%Z" in format:
        offset, name = _offset(int(mktime(tuple(t)))), _zone_name()
        return _write(format, (year, month, day, *t[3:7], t[7] or 1, 0), _zone(offset), name)
    return _write(format, (year, month, day, *t[3:7], t[7] or 1, 0))


def asctime(t=None):
    if t is None:
        t = localtime()
    return f"{_DAYS[t[6]][:3]} {_MONTHS[t[1] - 1][:3]} {t[2]:2} {t[3]:02}:{t[4]:02}:{t[5]:02} {t[0]}"


def ctime(seconds=None):
    return asctime(localtime(seconds))


def _parse(text, format):
    """What `strptime` finds: a dict of the letters behind `%`."""
    def wrong():
        return ValueError(f"time data {text!r} does not match format {format!r}")

    if not isinstance(text, str):
        raise TypeError(f"strptime() argument 0 must be str, not {type(text)}")
    if not isinstance(format, str):
        raise TypeError(f"strptime() argument 1 must be str, not {type(format)}")
    for short, long in (("%c", "%a %b %d %H:%M:%S %Y"), ("%x", "%m/%d/%y"), ("%X", "%H:%M:%S"),
                        ("%T", "%H:%M:%S"), ("%R", "%H:%M"), ("%D", "%m/%d/%y"), ("%F", "%Y-%m-%d")):
        full = format if short == "%c" else full
        full = full.replace(short, long)
    sizes = {"d": 2, "m": 2, "y": 2, "Y": 4, "H": 2, "I": 2, "M": 2, "S": 2, "j": 3, "f": 6, "w": 1,
             "u": 1, "U": 2, "W": 2}
    least = {"d": 1, "m": 1, "I": 1, "j": 1, "u": 1}
    most = {"d": 31, "m": 12, "H": 23, "I": 12, "M": 59, "S": 61, "j": 366, "w": 6, "u": 7, "U": 53,
            "W": 53}
    found = {}
    at = 0
    n = 0
    while n < len(full):
        c = full[n]
        n += 1
        if c.isspace():
            if at >= len(text) or not text[at].isspace():
                raise wrong()
            while at < len(text) and text[at].isspace():
                at += 1
            while n < len(full) and full[n].isspace():
                n += 1
            continue
        if c != "%":
            if text[at:at + 1].lower() != c.lower():
                raise wrong()
            at += 1
            continue
        c = full[n:n + 1]
        n += 1
        if not c:
            raise ValueError(f"stray % in format {format!r}")
        if c == "%":
            if text[at:at + 1] != "%":
                raise wrong()
            at += 1
        elif c in sizes:
            end = at
            while end < len(text) and end - at < sizes[c] and text[end] in "0123456789":
                end += 1
            # As few digits as needed, when the number would be too large.
            while end > at and int(text[at:end]) > most.get(c, 999999):
                end -= 1
            if end == at or c == "Y" and end - at < 4 or c == "y" and end - at < 2 \
                    or int(text[at:end]) < least.get(c, 0):
                raise wrong()
            digits = text[at:end]
            found[c] = int(digits.ljust(6, "0") if c == "f" else digits)
            at = end
        elif c in "aAbBhp":
            names = {"a": [day[:3] for day in _DAYS], "A": _DAYS, "B": _MONTHS, "p": ("AM", "PM")}
            names = names.get(c) or [month[:3] for month in _MONTHS]
            for number, name in enumerate(names):
                if text[at:at + len(name)].lower() == name.lower():
                    found["b" if c in "Bh" else "a" if c == "A" else c] = number
                    at += len(name)
                    break
            else:
                raise wrong()
        elif c == "z":
            if text[at:at + 1] == "Z":
                found["z"] = 0
                at += 1
                continue
            digits = text[at + 1:at + 6].replace(":", "")[:4]
            if text[at:at + 1] not in ("+", "-") or len(digits) != 4 or not digits.isdigit():
                raise wrong()
            offset = int(digits[:2]) * 3600 + int(digits[2:]) * 60
            found["z"] = -offset if text[at] == "-" else offset
            at += 6 if text[at + 3:at + 4] == ":" else 5
        elif c == "Z":
            for name in ("UTC", "GMT", _zone_name()):
                if name and text[at:at + len(name)].lower() == name.lower():
                    found["Z"] = name
                    at += len(name)
                    break
            else:
                raise wrong()
        else:
            raise ValueError(f"{c!r} is a bad directive in format {format!r}")
    if at != len(text):
        raise ValueError(f"unconverted data remains: {text[at:]}")
    year = found.get("Y")
    if year is None and "y" in found:
        year = found["y"] + (1900 if found["y"] > 68 else 2000)
    found["year"] = year
    month = found.get("m", found["b"] + 1 if "b" in found else 1)
    day = found.get("d", 1)
    if "j" in found and "m" not in found and "b" not in found:
        _, month, day = _date_of(_day_number(year or 1900, 1, 1) + found["j"] - 1)
    if month == 2 and day > (29 if _leap(year or 1900) else 28) and not (day == 29 and year is None) \
            or month in (4, 6, 9, 11) and day > 30:
        raise ValueError(f"day {day} must be in range 1..{_length(year or 1900, month)} for month "
                         f"{month} in year {year or 1900}")
    hour = found.get("H", 0)
    if "I" in found and "H" not in found:
        hour = found["I"] % 12 + 12 * found.get("p", 0)
    return (year, month, day, hour, found.get("M", 0), found.get("S", 0), found.get("f", 0),
            found.get("z"))


def _length(year, month):
    if month == 2:
        return 29 if _leap(year) else 28
    return 30 if month in (4, 6, 9, 11) else 31


def strptime(string, format="%a %b %d %H:%M:%S %Y"):
    year, month, day, hour, minute, second, _, _ = _parse(string, format)
    year = 1900 if year is None else year
    number = _day_number(year, month, day)
    return struct_time((year, month, day, hour, minute, second, (number + 6) % 7,
                        number - _day_number(year, 1, 1) + 1, -1))


def time_ns():
    return int(time() * 1_000_000_000)


def monotonic_ns():
    return int(monotonic() * 1_000_000_000)


perf_counter = process_time = thread_time = monotonic
perf_counter_ns = process_time_ns = monotonic_ns


def sleep(seconds):
    raise RuntimeError("time.sleep() would stop the whole server. Use mod.set_timer(seconds, "
                       "function) or a Scheduler for what comes later")


timezone = -_offset(_seconds(gmtime()[0], 1, 1))
altzone = -_offset(_seconds(gmtime()[0], 7, 1))
if altzone > timezone:
    timezone, altzone = altzone, timezone
daylight = int(timezone != altzone)
tzname = (_zone_name(), _zone_name())
