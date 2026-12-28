//! What time a response says it is: the time of the machine, or the one a service or a request asks for
//! (`X-Mimicway-Time`), fixed at an instant or shifted by a duration. It follows the request across awaits, as the
//! locale of the fake data does; templates, scripts and fake data read it through `now_ms`. Everything that runs
//! Mimicway itself (delays, time limits, the request log) keeps the time of the machine.
use super::template_dates::iso_to_millis;

tokio::task_local! {
    pub(crate) static CLOCK: Clock;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clock {
    /// Always this instant, in milliseconds since 1970 (UTC).
    Fixed(i64),
    /// The time of the machine and this many milliseconds.
    Shifted(i64),
}

impl Default for Clock {
    fn default() -> Self {
        Self::Shifted(0)
    }
}

/// 9999-12-31T23:59:59.999Z: past it, a year has five digits and no date format of the responses holds it.
pub(crate) const LAST: i64 = 253_402_300_799_999;

impl Clock {
    /// An ISO 8601 date or date-time from 1970 to 9999 (`2026-12-31T10:00:00Z`; UTC without an offset, midnight without
    /// a time), or a duration in days, hours, minutes and seconds (`+2d`, `-1h30m`). A duration without a sign goes
    /// forward: in the query of an address, `+2d` arrives as ` 2d`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(instant) = iso_to_millis(text) {
            return (0..=LAST)
                .contains(&instant)
                .then_some(Self::Fixed(instant));
        }
        let (sign, mut rest) = match text.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, text.strip_prefix('+').unwrap_or(text)),
        };
        let mut total: i64 = 0;
        let mut units = [
            ('d', 86_400_000),
            ('h', 3_600_000),
            ('m', 60_000),
            ('s', 1000),
        ]
        .into_iter();
        // Each unit once at most, the longest first.
        while !rest.is_empty() {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let count: i64 = rest[..digits].parse().ok()?;
            rest = &rest[digits..];
            let (unit, millis) = units.find(|(unit, _)| rest.starts_with(*unit))?;
            rest = &rest[unit.len_utf8()..];
            total = total.checked_add(count.checked_mul(millis)?)?;
        }
        (units.len() < 4 && total <= LAST).then_some(Self::Shifted(sign * total))
    }

    /// The clock of a response: the one the request says, else that of its service. `None` when the request says one
    /// that cannot be read: a response at another time than the one asked for would look right.
    pub fn of(service: Option<&str>, asked: Option<&str>) -> Option<Self> {
        match asked {
            Some(text) => Self::parse(text),
            None => Some(service.and_then(Self::parse).unwrap_or_default()),
        }
    }

    fn now_ms(self) -> i64 {
        match self {
            Self::Fixed(instant) => instant,
            Self::Shifted(by) => (of_the_machine() + by).clamp(0, LAST),
        }
    }
}

fn of_the_machine() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// The time of the response being made, in milliseconds since 1970 (UTC), never negative.
pub(crate) fn now_ms() -> i64 {
    CLOCK.try_with(|clock| *clock).unwrap_or_default().now_ms()
}

pub(crate) fn now_secs() -> i64 {
    now_ms() / 1000
}

#[cfg(test)]
mod tests;
