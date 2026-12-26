//! The date and the time of the server, in its time zone.

use cs_mod_api::LiveValue;

use super::{Answer, FromLive, ask};
use crate::bridge::HostBridge;

/// What a clock and a calendar show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// Seconds since 1970.
    pub unix: i64,
    pub year: i64,
    /// From 1, as `day` and `yearday`.
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    /// From 0 for Sunday.
    pub weekday: i64,
    pub yearday: i64,
}

impl FromLive for Moment {
    fn from_live(value: LiveValue) -> Option<Self> {
        let all = Vec::<i64>::from_live(value)?;
        let [
            unix,
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday,
            yearday,
        ] = all.try_into().ok()?;
        Some(Self {
            unix,
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday,
            yearday,
        })
    }
}

/// `None` is now.
fn at(at: Option<i64>) -> LiveValue {
    at.map_or(LiveValue::None, LiveValue::Int)
}

pub fn now(host: &mut impl HostBridge) -> Answer<Moment> {
    ask(host, "clock_now", &[])
}

/// The same for another time, in seconds since 1970.
pub fn moment(host: &mut impl HostBridge, unix: i64) -> Answer<Moment> {
    ask(host, "clock_now", &[unix.into()])
}

/// A time as text, by the letters of C's `strftime`: `%Y-%m-%d %H:%M`.
pub fn format(host: &mut impl HostBridge, format: &str, unix: Option<i64>) -> Answer<String> {
    ask(host, "clock_format", &[format.into(), at(unix)])
}

/// The time a text says, read by the same letters; what it does not say is as now.
pub fn parse(host: &mut impl HostBridge, text: &str, format: &str) -> Answer<Option<i64>> {
    ask(host, "clock_parse", &[text.into(), format.into()])
}
