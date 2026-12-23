//! Местное время по часам: его даёт программа `date`, она же знает пояс.

use std::fmt;

use super::changelog::{Date, parse_date};
use crate::infra::process;

/// Вид, в котором время печатает `date` и хранит файл состояния.
const FORMAT: &str = "+%s %Y-%m-%d %H:%M";

const SECONDS_IN_DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTime {
    /// Секунды с начала 1970 года.
    pub seconds: u64,
    pub date: Date,
    pub hour: u8,
    pub minute: u8,
}

impl LocalTime {
    /// Который час; `None` - `date` не ответила.
    pub fn now() -> Option<Self> {
        let output = process::call("date", &[FORMAT], None, None, process::LOCAL_TIMEOUT);

        Self::parse(&output.ok()?)
    }

    /// Время вида `1797861720 2026-12-21 14:02`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        let seconds = parts.next()?.parse().ok()?;
        let date = parse_date(parts.next()?)?;
        let (hour, minute) = parts.next()?.split_once(':')?;
        let (hour, minute): (u8, u8) = (hour.parse().ok()?, minute.parse().ok()?);

        (hour < 24 && minute < 60).then_some(LocalTime {
            seconds,
            date,
            hour,
            minute,
        })
    }

    /// Сколько секунд осталось до полуночи. Минута считается полной: полночь не наступит раньше.
    pub fn seconds_to_midnight(&self) -> u64 {
        SECONDS_IN_DAY - (u64::from(self.hour) * 60 + u64::from(self.minute)) * 60
    }
}

impl fmt::Display for LocalTime {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let (year, month, day) = self.date;
        let (seconds, hour, minute) = (self.seconds, self.hour, self.minute);

        write!(
            out,
            "{seconds} {year}-{month:02}-{day:02} {hour:02}:{minute:02}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_read_back_as_it_was_written() {
        let time = LocalTime {
            seconds: 1_797_861_720,
            date: (2026, 12, 1),
            hour: 4,
            minute: 2,
        };
        assert_eq!(time.to_string(), "1797861720 2026-12-01 04:02");
        assert_eq!(LocalTime::parse(&time.to_string()), Some(time));
        for text in [
            "",
            "1 2026-12-01",
            "1 2026-12-01 24:00",
            "1 2026-12-01 1:60",
            "x 2026-12-01 1:1",
        ] {
            assert_eq!(LocalTime::parse(text), None, "{text}");
        }
        assert!(LocalTime::now().is_some());
    }

    #[test]
    fn midnight_is_counted_from_the_start_of_the_minute() {
        let left = |text: &str| LocalTime::parse(text).unwrap().seconds_to_midnight();
        assert_eq!(left("1 2026-12-01 00:00"), 86400);
        assert_eq!(left("1 2026-12-01 23:59"), 60);
        assert_eq!(left("1 2026-12-01 14:02"), (9 * 60 + 58) * 60);
    }
}
