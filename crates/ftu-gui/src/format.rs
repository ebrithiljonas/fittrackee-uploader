//! Turning numbers into text.

use chrono::{DateTime, Local, Utc};
use chrono_tz::Tz;

const METRES_PER_MILE: f64 = 1609.344;
const METRES_PER_FOOT: f64 = 0.3048;

#[derive(Debug, Clone, Copy, Default)]
pub struct Units {
    pub imperial: bool,
    /// Dates are shown the way FitTrackee shows them: in the time zone of the profile. Without
    /// one, in that of this computer.
    pub timezone: Option<Tz>,
}

impl Units {
    pub fn new(imperial: bool, timezone: Option<&str>) -> Self {
        Self {
            imperial,
            timezone: timezone.and_then(|t| t.parse().ok()),
        }
    }

    /// Value and unit.
    pub fn distance(self, metres: f64) -> (String, &'static str) {
        let (value, unit) = if self.imperial {
            (metres / METRES_PER_MILE, "mi")
        } else {
            (metres / 1000.0, "km")
        };
        (format!("{value:.2}"), unit)
    }

    pub fn height(self, metres: f64) -> (String, &'static str) {
        if self.imperial {
            (format!("{:.0}", metres / METRES_PER_FOOT), "ft")
        } else {
            (format!("{metres:.0}"), "m")
        }
    }

    /// "Thu 12 Nov 2026"
    pub fn day(self, time: DateTime<Utc>) -> String {
        self.format(time, "%a %-d %b %Y")
    }

    pub fn clock(self, time: DateTime<Utc>) -> String {
        self.format(time, "%H:%M")
    }

    fn format(self, time: DateTime<Utc>, pattern: &str) -> String {
        match self.timezone {
            Some(zone) => time.with_timezone(&zone).format(pattern).to_string(),
            None => time.with_timezone(&Local).format(pattern).to_string(),
        }
    }
}

/// `45:00` or `1:24:10`.
pub fn duration(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn formats() {
        assert_eq!(duration(2700), "45:00");
        assert_eq!(duration(5050), "1:24:10");
        let metric = Units::new(false, Some("America/New_York"));
        assert_eq!(metric.distance(8370.0), ("8.37".into(), "km"));
        let time = Utc.with_ymd_and_hms(2026, 11, 13, 2, 30, 0).unwrap();
        assert_eq!(metric.day(time), "Thu 12 Nov 2026");
        assert_eq!(metric.clock(time), "21:30");
        assert_eq!(
            Units::new(true, Some("nowhere")).distance(1609.344).0,
            "1.00"
        );
    }
}
