//! The wall-clock date for gameplay (M21 21.37): Unreal's `FDateTime::Now` / `UtcNow`, Godot's
//! `Time.get_unix_time_from_system` and `get_datetime_dict_from_system`. The engine reads the
//! wall clock once, when a session's first tick runs, logs it as an external input (a replay
//! reads the log instead), and dates are that start plus the session's real time (the sum of
//! unscaled fixed steps), so every run of a recording sees the same dates. Dates are UTC.

use serde::{Deserialize, Serialize};

/// The external-input source the session's wall-clock start is logged under.
pub const WALL_CLOCK_SOURCE: &str = "clock.wall";

/// Milliseconds in a day.
const DAY_MS: i64 = 86_400_000;

/// The session's wall-clock start (a play-world resource; carried across level travel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WallClock {
    /// Unix time in milliseconds when the session's first tick ran.
    pub origin_unix_ms: i64,
}

impl WallClock {
    /// The date `real_time` seconds after the start (negative or non-finite times count as 0).
    pub fn at(&self, real_time: f64) -> DateTime {
        let elapsed = match real_time.is_finite() && real_time > 0.0 {
            true => (real_time * 1e3).round().min(i64::MAX as f64) as i64,
            false => 0,
        };
        DateTime {
            unix_ms: self.origin_unix_ms.saturating_add(elapsed),
        }
    }

    /// The logged payload (decimal milliseconds).
    pub fn payload(&self) -> String {
        self.origin_unix_ms.to_string()
    }

    /// Reads a logged payload.
    pub fn from_payload(payload: &str) -> Result<Self, String> {
        payload
            .trim()
            .parse()
            .map(|origin_unix_ms| Self { origin_unix_ms })
            .map_err(|e| format!("{WALL_CLOCK_SOURCE} payload {payload:?}: {e}"))
    }
}

/// A UTC instant in Unix milliseconds (Unreal's `FDateTime`, Godot's unix time).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct DateTime {
    /// Milliseconds since 1970-01-01T00:00:00Z.
    pub unix_ms: i64,
}

/// A date's calendar fields (Godot's `get_datetime_dict_from_system`; Unreal's `FDateTime`
/// getters). Months and days count from 1; `weekday` is 0 for Sunday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CivilTime {
    /// The year (proleptic Gregorian).
    pub year: i64,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    /// 0 (Sunday) to 6 (Saturday).
    pub weekday: u32,
    /// 0 to 23.
    pub hour: u32,
    /// 0 to 59.
    pub minute: u32,
    /// 0 to 59.
    pub second: u32,
    /// 0 to 999.
    pub millisecond: u32,
}

impl DateTime {
    /// Unix time in seconds (Godot's `get_unix_time_from_system`).
    pub fn unix_seconds(&self) -> f64 {
        self.unix_ms as f64 / 1e3
    }

    /// Its calendar fields in UTC.
    pub fn civil(&self) -> CivilTime {
        let days = self.unix_ms.div_euclid(DAY_MS);
        let ms = self.unix_ms.rem_euclid(DAY_MS) as u32;
        let (year, month, day) = civil_from_days(days);
        CivilTime {
            year,
            month,
            day,
            weekday: (days + 4).rem_euclid(7) as u32,
            hour: ms / 3_600_000,
            minute: ms / 60_000 % 60,
            second: ms / 1000 % 60,
            millisecond: ms % 1000,
        }
    }

    /// ISO 8601 without a zone, `YYYY-MM-DDTHH:MM:SS` (Godot's
    /// `get_datetime_string_from_system`; Unreal's `ToIso8601` without milliseconds).
    pub fn iso8601(&self) -> String {
        let c = self.civil();
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            c.year, c.month, c.day, c.hour, c.minute, c.second
        )
    }
}

/// Year, month and day of `days` since 1970-01-01 (Howard Hinnant's `civil_from_days`, public
/// domain).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_known_dates() {
        let c = DateTime { unix_ms: 0 }.civil();
        assert_eq!((c.year, c.month, c.day, c.weekday), (1970, 1, 1, 4));
        // 2000-02-29T12:34:56.789Z, a Tuesday: 11016 days and 45296.789 s.
        let leap = DateTime {
            unix_ms: 11_016 * DAY_MS + 45_296_789,
        };
        let c = leap.civil();
        assert_eq!((c.year, c.month, c.day, c.weekday), (2000, 2, 29, 2));
        assert_eq!(
            (c.hour, c.minute, c.second, c.millisecond),
            (12, 34, 56, 789)
        );
        assert_eq!(leap.iso8601(), "2000-02-29T12:34:56");
        // One millisecond before the epoch is 1969-12-31T23:59:59.999, a Wednesday.
        let c = DateTime { unix_ms: -1 }.civil();
        assert_eq!((c.year, c.month, c.day, c.weekday), (1969, 12, 31, 3));
        assert_eq!(
            (c.hour, c.minute, c.second, c.millisecond),
            (23, 59, 59, 999)
        );
    }

    #[test]
    fn a_wall_clock_adds_real_time_and_round_trips() {
        let w = WallClock {
            origin_unix_ms: 1_000,
        };
        assert_eq!(w.at(1.5).unix_ms, 2_500);
        assert_eq!(w.at(f64::NAN).unix_ms, 1_000);
        assert_eq!(w.at(-3.0).unix_ms, 1_000);
        assert_eq!(WallClock::from_payload(&w.payload()), Ok(w));
        assert!(WallClock::from_payload("soon").is_err());
    }
}
