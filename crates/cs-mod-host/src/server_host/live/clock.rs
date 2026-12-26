//! The date and the time of the server.

use cs_amxx::clock;

use super::*;

/// They need no permission.
pub(super) fn is_read(name: &str) -> bool {
    FUNCTIONS.iter().any(|f| f.0 == name)
}

pub(super) const FUNCTIONS: &[Function] = &[
    ("clock_now", Permission::Timers, Live, |c| c.clock_now()),
    ("clock_format", Permission::Timers, Live, |c| {
        let (format, at) = (c.text(0)?, c.moment(1)?);
        let text = clock::format_time(&format, at).ok_or_else(|| c.no_date(1))?;
        Ok(LiveValue::Text(text))
    }),
    ("clock_parse", Permission::Timers, Live, |c| {
        let (text, format) = (c.text(0)?, c.text(1)?);
        let at = clock::parse_time(&text, &format, clock::unix_now());
        Ok(at.map_or(LiveValue::None, LiveValue::Int))
    }),
];

impl Call<'_, '_> {
    /// Seconds since 1970, now if they are not given.
    pub(super) fn moment(&self, at: usize) -> Result<i64, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(clock::unix_now()),
            _ => self.int(at),
        }
    }

    pub(super) fn no_date(&self, at: usize) -> LiveError {
        self.wrong(at, "seconds since 1970, up to the year 9999")
    }

    /// `clock_now(at)`: seconds since 1970, then year, month, day, hour, minute, second, day of the
    /// week from Sunday, day of the year.
    fn clock_now(&mut self) -> Answer {
        let at = self.moment(0)?;
        let parts = clock::local_time(at).ok_or_else(|| self.no_date(0))?;
        let all = std::iter::once(at).chain(parts);
        Ok(LiveValue::List(all.map(LiveValue::Int).collect()))
    }
}
