"""The module `datetime`."""

from _native import strftime as _write
from time import (_DAYS, _EPOCH, _MONTHS, _date_of, _day_number, _length, _offset, _parse, _seconds,
                  _zone, _zone_name, struct_time as _struct_time, time as _time)

MINYEAR, MAXYEAR = 1, 9999


def _whole(value, what=None):
    if isinstance(value, bool) or not isinstance(value, int):
        if isinstance(value, bool):
            return int(value)
        raise TypeError(f"'{type(value).__name__}' object cannot be interpreted as an integer")
    return value


def _check_date(year, month, day):
    if not MINYEAR <= _whole(year) <= MAXYEAR:
        raise ValueError(f"year must be in {MINYEAR}..{MAXYEAR}, not {year}")
    if not 1 <= _whole(month) <= 12:
        raise ValueError(f"month must be in 1..12, not {month}")
    most = _length(year, month)
    if not 1 <= _whole(day) <= most:
        raise ValueError(f"day {day} must be in range 1..{most} for month {month} in year {year}")


def _check_time(hour, minute, second, microsecond):
    for value, most, name in ((hour, 23, "hour"), (minute, 59, "minute"), (second, 59, "second"),
                              (microsecond, 999999, "microsecond")):
        if not 0 <= _whole(value) <= most:
            raise ValueError(f"{name} must be in 0..{most}, not {value}")


_NOT_GIVEN = object()


def _all_given(*values):
    for at, value in enumerate(values):
        if value is _NOT_GIVEN:
            name = ("year", "month", "day")[at]
            raise TypeError(f"function missing required argument '{name}' (pos {at + 1})")


def _round(x):
    """To the nearest whole number, a half to the even one."""
    return round(x)


class timedelta:
    __slots__ = ("_all",)

    def __new__(cls, days=0, seconds=0, microseconds=0, milliseconds=0, minutes=0, hours=0, weeks=0):
        whole = 0
        rest = 0.0
        for value, size, name in ((days, 86400000000, "days"), (seconds, 1000000, "seconds"),
                                  (microseconds, 1, "microseconds"),
                                  (milliseconds, 1000, "milliseconds"),
                                  (minutes, 60000000, "minutes"), (hours, 3600000000, "hours"),
                                  (weeks, 604800000000, "weeks")):
            if isinstance(value, int):
                whole += value * size
            elif isinstance(value, float):
                if value != value:
                    raise ValueError("cannot convert float NaN to integer")
                if value in (float("inf"), float("-inf")):
                    raise OverflowError("cannot convert float infinity to integer")
                first = int(value)
                whole += first * size
                part = (value - first) * size
                whole += int(part)
                rest += part - int(part)
            else:
                raise TypeError(f"unsupported type for timedelta {name} component: "
                                f"{type(value).__name__}")
        return cls._of(whole + _round(rest))

    @classmethod
    def _of(cls, microseconds):
        if abs(microseconds) > 86400000000 * 999999999 + 86399999999:
            raise OverflowError(f"days={microseconds // 86400000000}; must have magnitude <= 999999999")
        self = object.__new__(cls)
        object.__setattr__(self, "_all", microseconds)
        return self

    def __setattr__(self, name, value):
        if name in ("days", "seconds", "microseconds"):
            raise AttributeError(f"attribute {name!r} of 'datetime.timedelta' objects is not writable")
        raise AttributeError(f"'datetime.timedelta' object has no attribute {name!r}")

    @property
    def days(self):
        return self._all // 86400000000

    @property
    def seconds(self):
        return self._all // 1000000 % 86400

    @property
    def microseconds(self):
        return self._all % 1000000

    def total_seconds(self):
        return self._all / 1000000

    def __repr__(self):
        parts = [f"{name}={value}" for name, value in (("days", self.days), ("seconds", self.seconds),
                                                       ("microseconds", self.microseconds)) if value]
        return f"datetime.timedelta({', '.join(parts) or '0'})"

    def __str__(self):
        seconds = self.seconds
        text = f"{seconds // 3600}:{seconds // 60 % 60:02}:{seconds % 60:02}"
        if self.days:
            text = f"{self.days} day{'' if abs(self.days) == 1 else 's'}, {text}"
        if self.microseconds:
            text += f".{self.microseconds:06}"
        return text

    def __add__(self, other):
        if not isinstance(other, timedelta):
            return NotImplemented
        return timedelta._of(self._all + other._all)

    __radd__ = __add__

    def __sub__(self, other):
        if not isinstance(other, timedelta):
            return NotImplemented
        return timedelta._of(self._all - other._all)

    def __rsub__(self, other):
        if not isinstance(other, timedelta):
            return NotImplemented
        return timedelta._of(other._all - self._all)

    def __neg__(self):
        return timedelta._of(-self._all)

    def __pos__(self):
        return self

    def __abs__(self):
        return timedelta._of(abs(self._all))

    def __mul__(self, other):
        if isinstance(other, int):
            return timedelta._of(self._all * other)
        if isinstance(other, float):
            a, b = other.as_integer_ratio()
            return timedelta._of(_divide(self._all * a, b))
        return NotImplemented

    __rmul__ = __mul__

    def __truediv__(self, other):
        if isinstance(other, timedelta):
            return self._all / other._all
        if isinstance(other, int):
            return timedelta._of(_divide(self._all, other))
        if isinstance(other, float):
            a, b = other.as_integer_ratio()
            return timedelta._of(_divide(b * self._all, a))
        return NotImplemented

    def __floordiv__(self, other):
        if isinstance(other, timedelta):
            return self._all // other._all
        if isinstance(other, int):
            return timedelta._of(self._all // other)
        return NotImplemented

    def __mod__(self, other):
        if isinstance(other, timedelta):
            return timedelta._of(self._all % other._all)
        return NotImplemented

    def __divmod__(self, other):
        if isinstance(other, timedelta):
            return self // other, self % other
        return NotImplemented

    def __eq__(self, other):
        return self._all == other._all if isinstance(other, timedelta) else NotImplemented

    def __lt__(self, other):
        return self._all < other._all if isinstance(other, timedelta) else NotImplemented

    def __le__(self, other):
        return self._all <= other._all if isinstance(other, timedelta) else NotImplemented

    def __gt__(self, other):
        return self._all > other._all if isinstance(other, timedelta) else NotImplemented

    def __ge__(self, other):
        return self._all >= other._all if isinstance(other, timedelta) else NotImplemented

    def __hash__(self):
        return hash((self.days, self.seconds, self.microseconds))

    def __bool__(self):
        return self._all != 0


def _divide(a, b):
    """`a / b` to the nearest whole number, a half to the even one."""
    if b < 0:
        a, b = -a, -b
    whole, rest = divmod(a, b)
    if rest * 2 > b or rest * 2 == b and whole % 2:
        whole += 1
    return whole


timedelta.min = timedelta(-999999999)
timedelta.max = timedelta._of(86400000000 * 1000000000 - 1)
timedelta.resolution = timedelta(microseconds=1)


class tzinfo:
    def utcoffset(self, dt):
        raise NotImplementedError("a tzinfo subclass must implement utcoffset()")

    def tzname(self, dt):
        raise NotImplementedError("a tzinfo subclass must implement tzname()")

    def dst(self, dt):
        raise NotImplementedError("a tzinfo subclass must implement dst()")


class timezone(tzinfo):
    def __init__(self, offset, name=None):
        if not isinstance(offset, timedelta):
            raise TypeError("timezone() argument 1 must be datetime.timedelta, not "
                            f"{type(offset).__name__}")
        if not abs(offset) < timedelta(1):
            raise ValueError("offset must be a timedelta strictly between -timedelta(hours=24) and "
                             f"timedelta(hours=24), not {offset!r}")
        self._offset, self._name = offset, name

    def utcoffset(self, dt):
        return self._offset

    def tzname(self, dt):
        if self._name is not None:
            return self._name
        return "UTC" + _shown_offset(self._offset) if self._offset else "UTC"

    def dst(self, dt):
        return None

    def __eq__(self, other):
        return self._offset == other._offset if isinstance(other, timezone) else NotImplemented

    def __hash__(self):
        return hash(self._offset)

    def __str__(self):
        return self.tzname(None)

    def __repr__(self):
        if self is timezone.utc:
            return "datetime.timezone.utc"
        name = "" if self._name is None else f", {self._name!r}"
        return f"datetime.timezone({self._offset!r}{name})"


timezone.utc = UTC = timezone(timedelta(0))


def _shown_offset(offset):
    if offset is None:
        return ""
    sign = "-" if offset < timedelta(0) else "+"
    seconds = abs(offset)._all // 1000000
    text = f"{sign}{seconds // 3600:02}:{seconds // 60 % 60:02}"
    return text + (f":{seconds % 60:02}" if seconds % 60 else "")


class IsoCalendarDate(tuple):
    __slots__ = ()
    year = property(lambda self: self[0])
    week = property(lambda self: self[1])
    weekday = property(lambda self: self[2])

    def __repr__(self):
        return f"datetime.IsoCalendarDate(year={self[0]}, week={self[1]}, weekday={self[2]})"


class date:
    __slots__ = ("_date",)

    def __new__(cls, year=_NOT_GIVEN, month=_NOT_GIVEN, day=_NOT_GIVEN):
        _all_given(year, month, day)
        _check_date(year, month, day)
        self = object.__new__(cls)
        object.__setattr__(self, "_date", (year, month, day))
        return self

    def __setattr__(self, name, value):
        raise AttributeError(f"attribute {name!r} of 'datetime.{type(self).__name__}' objects is not "
                             "writable")

    @classmethod
    def today(cls):
        return cls.fromtimestamp(_time())

    @classmethod
    def fromtimestamp(cls, timestamp):
        seconds = int(timestamp // 1)
        return cls.fromordinal((seconds + _offset(seconds)) // 86400 + _EPOCH)

    @classmethod
    def fromordinal(cls, ordinal):
        if ordinal < 1:
            raise ValueError("ordinal must be >= 1")
        year, month, day = _date_of(ordinal)
        return cls(year, month, day)

    @classmethod
    def fromisoformat(cls, date_string):
        if not isinstance(date_string, str):
            raise TypeError("fromisoformat: argument must be str")
        return cls(*_read_date(date_string, date_string))

    @classmethod
    def strptime(cls, date_string, format):
        year, month, day = _parse(date_string, format)[:3]
        return cls(1900 if year is None else year, month, day)

    year = property(lambda self: self._date[0])
    month = property(lambda self: self._date[1])
    day = property(lambda self: self._date[2])

    def toordinal(self):
        return _day_number(*self._date)

    def weekday(self):
        return (self.toordinal() + 6) % 7

    def isoweekday(self):
        return self.weekday() + 1

    def isocalendar(self):
        # The week belongs to the year that its Thursday is in.
        thursday = self.toordinal() - self.weekday() + 3
        year = _date_of(thursday)[0]
        week = (thursday - _day_number(year, 1, 1)) // 7 + 1
        return IsoCalendarDate((year, week, self.isoweekday()))

    def isoformat(self):
        year, month, day = self._date
        return f"{year:04}-{month:02}-{day:02}"

    def __str__(self):
        return self.isoformat()

    def __repr__(self):
        return f"datetime.{type(self).__qualname__}({', '.join(map(str, self._date))})"

    def _parts(self):
        return (0, 0, 0), 0

    def timetuple(self):
        (hour, minute, second), _ = self._parts()
        ordinal = self.toordinal()
        return _struct_time((*self._date, hour, minute, second, (ordinal + 6) % 7,
                             ordinal - _day_number(self.year, 1, 1) + 1, -1))

    def strftime(self, format):
        if not isinstance(format, str):
            raise TypeError(f"strftime() argument 1 must be str, not {type(format).__name__}")
        clock, micro = self._parts()
        ordinal = self.toordinal()
        offset = name = ""
        if isinstance(self, datetime) and self.tzinfo is not None:
            offset = _shown_offset(self.utcoffset()).replace(":", "")
            name = self.tzname() or ""
        return _write(format, (*self._date, *clock, (ordinal + 6) % 7,
                               ordinal - _day_number(self.year, 1, 1) + 1, micro), offset, name)

    def __format__(self, fmt):
        return self.strftime(fmt) if fmt else str(self)

    def ctime(self):
        (hour, minute, second), _ = self._parts()
        year, month, day = self._date
        return (f"{_DAYS[self.weekday()][:3]} {_MONTHS[month - 1][:3]} {day:2} "
                f"{hour:02}:{minute:02}:{second:02} {year:04}")

    def replace(self, year=None, month=None, day=None):
        own = self._date
        return type(self)(own[0] if year is None else year, own[1] if month is None else month,
                          own[2] if day is None else day)

    def _same(self, other):
        return isinstance(other, date) and not isinstance(other, datetime)

    def __eq__(self, other):
        return self._date == other._date if self._same(other) else NotImplemented

    def __lt__(self, other):
        return self._date < other._date if self._same(other) else NotImplemented

    def __le__(self, other):
        return self._date <= other._date if self._same(other) else NotImplemented

    def __gt__(self, other):
        return self._date > other._date if self._same(other) else NotImplemented

    def __ge__(self, other):
        return self._date >= other._date if self._same(other) else NotImplemented

    def __hash__(self):
        return hash(self._date)

    def __add__(self, other):
        if not isinstance(other, timedelta):
            return NotImplemented
        ordinal = self.toordinal() + other.days
        if not 1 <= ordinal <= 3652059:
            raise OverflowError("date value out of range")
        return type(self).fromordinal(ordinal)

    __radd__ = __add__

    def __sub__(self, other):
        if isinstance(other, timedelta):
            return self + timedelta(-other.days)
        if self._same(other):
            return timedelta(self.toordinal() - other.toordinal())
        return NotImplemented


date.min, date.max = date(1, 1, 1), date(9999, 12, 31)
date.resolution = timedelta(1)


def _read_date(text, whole):
    parts = text.split("-")
    if len(text) == 8 and text.isdigit():
        parts = [text[:4], text[4:6], text[6:]]
    if [len(part) for part in parts] != [4, 2, 2] or not all(part.isdigit() for part in parts):
        raise ValueError(f"Invalid isoformat string: {whole!r}")
    return [int(part) for part in parts]


def _read_time(text, whole):
    """Hour, minute, second, microsecond and zone."""
    wrong = ValueError(f"Invalid isoformat string: {whole!r}")
    zone = None
    if text.endswith(("Z", "z")):
        text, zone = text[:-1], timezone.utc
    for sign in "+-":
        if sign in text:
            text, offset = text.split(sign, 1)
            digits = offset.replace(":", "")
            if len(digits) not in (2, 4, 6) or not digits.isdigit():
                raise wrong
            digits = digits.ljust(6, "0")
            delta = timedelta(hours=int(digits[:2]), minutes=int(digits[2:4]), seconds=int(digits[4:]))
            zone = timezone(-delta if sign == "-" else delta) if delta else timezone.utc
    micro = 0
    for point in ".,":
        if point in text:
            text, digits = text.split(point, 1)
            if not digits.isdigit():
                raise wrong
            micro = int(digits[:6].ljust(6, "0"))
    digits = text.replace(":", "")
    if len(digits) not in (2, 4, 6) or not digits.isdigit() or micro and len(digits) != 6:
        raise wrong
    digits = digits.ljust(6, "0")
    return int(digits[:2]), int(digits[2:4]), int(digits[4:]), micro, zone


class time:
    __slots__ = ("_time", "_zone")

    def __new__(cls, hour=0, minute=0, second=0, microsecond=0, tzinfo=None, *, fold=0):
        _check_time(hour, minute, second, microsecond)
        self = object.__new__(cls)
        object.__setattr__(self, "_time", (hour, minute, second, microsecond))
        object.__setattr__(self, "_zone", tzinfo)
        return self

    def __setattr__(self, name, value):
        raise AttributeError(f"attribute {name!r} of 'datetime.time' objects is not writable")

    @classmethod
    def fromisoformat(cls, time_string):
        return cls(*_read_time(time_string.removeprefix("T"), time_string))

    @classmethod
    def strptime(cls, date_string, format):
        return cls(*_parse(date_string, format)[3:7])

    hour = property(lambda self: self._time[0])
    minute = property(lambda self: self._time[1])
    second = property(lambda self: self._time[2])
    microsecond = property(lambda self: self._time[3])
    tzinfo = property(lambda self: self._zone)
    fold = 0

    def utcoffset(self):
        return None if self._zone is None else self._zone.utcoffset(None)

    def tzname(self):
        return None if self._zone is None else self._zone.tzname(None)

    def isoformat(self, timespec="auto"):
        return _clock_text(self._time, timespec) + _shown_offset(self.utcoffset())

    def __str__(self):
        return self.isoformat()

    def __repr__(self):
        parts = list(map(str, self._time))
        while len(parts) > 2 and parts[-1] == "0":
            parts.pop()
        if self._zone is not None:
            parts.append(f"tzinfo={self._zone!r}")
        return f"datetime.time({', '.join(parts)})"

    def strftime(self, format):
        offset = _shown_offset(self.utcoffset()).replace(":", "")
        return _write(format, (1900, 1, 1, *self._time[:3], 0, 1, self._time[3]), offset,
                      self.tzname() or "")

    def __format__(self, fmt):
        return self.strftime(fmt) if fmt else str(self)

    def replace(self, hour=None, minute=None, second=None, microsecond=None, tzinfo=True):
        own = [old if new is None else new
               for old, new in zip(self._time, (hour, minute, second, microsecond))]
        return type(self)(*own, self._zone if tzinfo is True else tzinfo)

    def __eq__(self, other):
        return self._time == other._time if isinstance(other, time) else NotImplemented

    def __lt__(self, other):
        return self._time < other._time if isinstance(other, time) else NotImplemented

    def __le__(self, other):
        return self._time <= other._time if isinstance(other, time) else NotImplemented

    def __gt__(self, other):
        return self._time > other._time if isinstance(other, time) else NotImplemented

    def __ge__(self, other):
        return self._time >= other._time if isinstance(other, time) else NotImplemented

    def __hash__(self):
        return hash(self._time)


time.min, time.max = time(0, 0), time(23, 59, 59, 999999)
time.resolution = timedelta(microseconds=1)


def _clock_text(clock, timespec):
    hour, minute, second, micro = clock
    if timespec == "auto":
        timespec = "microseconds" if micro else "seconds"
    if timespec == "hours":
        return f"{hour:02}"
    if timespec == "minutes":
        return f"{hour:02}:{minute:02}"
    text = f"{hour:02}:{minute:02}:{second:02}"
    if timespec == "seconds":
        return text
    if timespec == "milliseconds":
        return f"{text}.{micro // 1000:03}"
    if timespec == "microseconds":
        return f"{text}.{micro:06}"
    raise ValueError("Unknown timespec value")


class datetime(date):
    __slots__ = ("_time", "_zone")

    def __new__(cls, year=_NOT_GIVEN, month=_NOT_GIVEN, day=_NOT_GIVEN, hour=0, minute=0, second=0,
                microsecond=0, tzinfo=None, *, fold=0):
        _all_given(year, month, day)
        _check_date(year, month, day)
        _check_time(hour, minute, second, microsecond)
        if tzinfo is not None and not isinstance(tzinfo, _tzinfo):
            raise TypeError("tzinfo argument must be None or of a tzinfo subclass, not type "
                            f"'{type(tzinfo).__name__}'")
        self = object.__new__(cls)
        object.__setattr__(self, "_date", (year, month, day))
        object.__setattr__(self, "_time", (hour, minute, second, microsecond))
        object.__setattr__(self, "_zone", tzinfo)
        return self

    @classmethod
    def _of(cls, microseconds, zone=None):
        """From the microseconds since the start of the year 1."""
        seconds, micro = divmod(microseconds, 1000000)
        days, seconds = divmod(seconds, 86400)
        if not 1 <= days <= 3652059:
            raise OverflowError("date value out of range")
        return cls(*_date_of(days), seconds // 3600, seconds // 60 % 60, seconds % 60, micro, zone)

    def _all(self):
        hour, minute, second, micro = self._time
        seconds = (self.toordinal() * 24 + hour) * 3600 + minute * 60 + second
        return seconds * 1000000 + micro

    def _utc(self):
        offset = self.utcoffset()
        return self._all() - (offset._all if offset is not None else 0)

    @classmethod
    def now(cls, tz=None):
        return cls.fromtimestamp(_time(), tz)

    @classmethod
    def today(cls):
        return cls.now()

    @classmethod
    def utcnow(cls):
        return cls.fromtimestamp(_time(), UTC).replace(tzinfo=None)

    @classmethod
    def fromtimestamp(cls, timestamp, tz=None):
        micro = _round(timestamp * 1000000) if isinstance(timestamp, int) else \
            int(timestamp // 1) * 1000000 + _round((timestamp % 1) * 1000000)
        start = _EPOCH * 86400000000
        if tz is None:
            return cls._of(start + micro + _offset(micro // 1000000) * 1000000)
        made = cls._of(start + micro, tz)
        return made + tz.utcoffset(made)

    @classmethod
    def utcfromtimestamp(cls, timestamp):
        return cls.fromtimestamp(timestamp, UTC).replace(tzinfo=None)

    @classmethod
    def combine(cls, date, time, tzinfo=True):
        return cls(*date._date, *time._time, time._zone if tzinfo is True else tzinfo)

    @classmethod
    def fromisoformat(cls, date_string):
        if not isinstance(date_string, str):
            raise TypeError("fromisoformat: argument must be str")
        size = 10 if date_string[4:5] == "-" else 8
        day = _read_date(date_string[:size], date_string)
        clock = date_string[size + 1:]
        if len(date_string) == size + 1:
            raise ValueError(f"Invalid isoformat string: {date_string!r}")
        return cls(*day, *(_read_time(clock, date_string) if clock else ()))

    @classmethod
    def strptime(cls, date_string, format):
        year, month, day, hour, minute, second, micro, zone = _parse(date_string, format)
        if zone is not None:
            zone = timezone(timedelta(seconds=zone)) if zone else UTC
        return cls(1900 if year is None else year, month, day, hour, minute, second, micro, zone)

    hour = property(lambda self: self._time[0])
    minute = property(lambda self: self._time[1])
    second = property(lambda self: self._time[2])
    microsecond = property(lambda self: self._time[3])
    tzinfo = property(lambda self: self._zone)
    fold = 0

    def _parts(self):
        return self._time[:3], self._time[3]

    def date(self):
        return date(*self._date)

    def time(self):
        return time(*self._time)

    def timetz(self):
        return time(*self._time, self._zone)

    def utcoffset(self):
        return None if self._zone is None else self._zone.utcoffset(self)

    def tzname(self):
        return None if self._zone is None else self._zone.tzname(self)

    def dst(self):
        return None if self._zone is None else self._zone.dst(self)

    def timestamp(self):
        if self._zone is None:
            seconds = self._all() // 1000000 - _EPOCH * 86400
            seconds -= _offset(seconds - _offset(seconds))
            return (seconds * 1000000 + self._time[3]) / 1000000
        return (self._utc() - _EPOCH * 86400000000) / 1000000

    def astimezone(self, tz=None):
        utc = self._utc() if self._zone is not None else \
            (_EPOCH * 86400000000 + _round(self.timestamp() * 1000000))
        if tz is None:
            offset = _offset((utc - _EPOCH * 86400000000) // 1000000)
            tz = timezone(timedelta(seconds=offset), _zone_name())
        made = type(self)._of(utc, tz)
        return made + tz.utcoffset(made)

    def replace(self, year=None, month=None, day=None, hour=None, minute=None, second=None,
                microsecond=None, tzinfo=True, *, fold=None):
        own = [old if new is None else new for old, new in
               zip((*self._date, *self._time), (year, month, day, hour, minute, second, microsecond))]
        return type(self)(*own, self._zone if tzinfo is True else tzinfo)

    def isoformat(self, sep="T", timespec="auto"):
        return (date.isoformat(self) + sep + _clock_text(self._time, timespec)
                + _shown_offset(self.utcoffset()))

    def __str__(self):
        return self.isoformat(" ")

    def __repr__(self):
        parts = list(map(str, (*self._date, *self._time)))
        while len(parts) > 5 and parts[-1] == "0":
            parts.pop()
        if self._zone is not None:
            parts.append(f"tzinfo={self._zone!r}")
        return f"datetime.{type(self).__qualname__}({', '.join(parts)})"

    def _order(self, other, what):
        if (self._zone is None) != (other._zone is None):
            raise TypeError(f"can't {what} offset-naive and offset-aware datetimes")
        return self._utc(), other._utc()

    def __eq__(self, other):
        if not isinstance(other, datetime):
            return NotImplemented
        return (self._zone is None) == (other._zone is None) and self._utc() == other._utc()

    def __lt__(self, other):
        if not isinstance(other, datetime):
            return NotImplemented
        a, b = self._order(other, "compare")
        return a < b

    def __le__(self, other):
        if not isinstance(other, datetime):
            return NotImplemented
        a, b = self._order(other, "compare")
        return a <= b

    def __gt__(self, other):
        if not isinstance(other, datetime):
            return NotImplemented
        a, b = self._order(other, "compare")
        return a > b

    def __ge__(self, other):
        if not isinstance(other, datetime):
            return NotImplemented
        a, b = self._order(other, "compare")
        return a >= b

    def __hash__(self):
        return hash(self._utc())

    def __add__(self, other):
        if not isinstance(other, timedelta):
            return NotImplemented
        return type(self)._of(self._all() + other._all, self._zone)

    __radd__ = __add__

    def __sub__(self, other):
        if isinstance(other, timedelta):
            return self + -other
        if not isinstance(other, datetime):
            return NotImplemented
        a, b = self._order(other, "subtract")
        return timedelta._of(a - b)


_tzinfo = tzinfo
datetime.min, datetime.max = datetime(1, 1, 1), datetime(9999, 12, 31, 23, 59, 59, 999999)
datetime.resolution = timedelta(microseconds=1)
