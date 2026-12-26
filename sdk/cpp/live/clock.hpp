// The date and the time of the server, in its time zone.

#pragma once

namespace cs16 {

/// What a clock and a calendar show.
struct Moment {
    bool ok = false;
    /// Seconds since 1970.
    int64_t time = 0;
    int32_t year = 0;
    int32_t month = 0;
    int32_t day = 0;
    int32_t hour = 0;
    int32_t minute = 0;
    int32_t second = 0;
    /// From 0 for Sunday.
    int32_t weekday = 0;
    /// From 1.
    int32_t yearday = 0;
};

namespace live {
inline Moment moment(const Args &args) {
    Answer answer("clock_now", args);
    Moment m;
    m.ok = answer.list() == 9;
    m.time = answer.integer();
    int32_t *parts[] = {&m.year,   &m.month,  &m.day,     &m.hour,
                        &m.minute, &m.second, &m.weekday, &m.yearday};
    for (int32_t *part : parts) {
        *part = static_cast<int32_t>(answer.integer());
    }
    return m;
}
} // namespace live

inline Moment now() { return live::moment(live::Args().none()); }

/// Another time, in seconds since 1970.
inline Moment local_time(int64_t time) { return live::moment(live::Args().integer(time)); }

/// A time by the letters of C's `strftime`, `%Y-%m-%d %H:%M`: `text()`.
inline live::Answer format_time(StrView format, int64_t time) {
    return {"clock_format", live::Args().text(format).integer(time)};
}

/// The time a text says, read by the same letters: `integer()`, 0 if it is no such time. What the
/// text does not say is as now.
inline live::Answer parse_time(StrView text, StrView format) {
    return {"clock_parse", live::Args().text(text).text(format)};
}

} // namespace cs16
