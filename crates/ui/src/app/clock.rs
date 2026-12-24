//! The person's clock, for the names the app gives by date and time. The engine's own defaults are in UTC.

#[cfg(not(target_arch = "wasm32"))]
use craft::i18n::{DateTime, TimeZone};

/// The local date and time as `2026-10-10 14:05`; `None` on the web, where the engine's default stands.
pub fn local_minute() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(minute(DateTime::from_system(std::time::SystemTime::now(), TimeZone::Local)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// The local day and time without the year, as `22 Dec 14:05`; `None` on the web.
pub fn local_day_and_minute() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(day_and_minute(DateTime::from_system(std::time::SystemTime::now(), TimeZone::Local)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// The local date and time `secs` after the Unix epoch, as [`local_minute`] writes it; `None` on the web.
pub fn local_minute_at(secs: i64) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(minute(DateTime::from_unix(secs, TimeZone::Local)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = secs;
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn minute(at: DateTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}", at.date.year, at.date.month, at.date.day, at.hour, at.minute)
}

#[cfg(not(target_arch = "wasm32"))]
fn day_and_minute(at: DateTime) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = usize::from(at.date.month).checked_sub(1).and_then(|m| MONTHS.get(m)).copied().unwrap_or_default();
    format!("{} {month} {:02}:{:02}", at.date.day, at.hour, at.minute)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_minute_reads_as_the_engines_default_name() {
        assert_eq!(minute(DateTime::from_unix(1_791_633_900, TimeZone::Utc)), "2026-10-10 12:05");
    }

    #[test]
    fn a_day_and_a_minute_read_without_the_year() {
        assert_eq!(day_and_minute(DateTime::from_unix(1_791_633_900, TimeZone::Utc)), "10 Oct 12:05");
        assert_eq!(day_and_minute(DateTime::from_unix(0, TimeZone::Utc)), "1 Jan 00:00");
    }
}
