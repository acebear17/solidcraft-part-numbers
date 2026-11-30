//! Dates from the host clock (spec §8). The clock gives milliseconds since 1970 (UTC); 0 means
//! the plugin has no clock permission, so anything that needs a date refuses it.

use crate::error::{Error, Result};

const MS_PER_DAY: u64 = 86_400_000;

/// Calendar date (UTC) of a millisecond timestamp.
pub fn date_from_ms(ms: u64) -> Result<(i64, u32, u32)> {
    if ms == 0 {
        return Err(Error::ClockUnavailable);
    }
    let days = i64::try_from(ms / MS_PER_DAY).map_err(|_| Error::ClockUnavailable)?;
    Ok(civil_from_days(days))
}

/// Four-digit year (UTC) of a millisecond timestamp.
pub fn year_from_ms(ms: u64) -> Result<i64> {
    date_from_ms(ms).map(|(y, _, _)| y)
}

/// `YYYY-MM-DD` (UTC), for history lines and CSV.
pub fn iso_date(ms: u64) -> Result<String> {
    let (y, m, d) = date_from_ms(ms)?;
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (H. Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // 0..=146096
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // 0..=399
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // 0..=365
    let mp = (5 * doy + 2) / 153; // 0..=11
    let day = doy - (153 * mp + 2) / 5 + 1; // 1..=31
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // 1..=12
    let year = yoe.saturating_add(era.saturating_mul(400)) + i64::from(month <= 2);
    (year, u32::try_from(month).unwrap_or(1), u32::try_from(day).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let rows = [
            (1, "1970-01-01"),
            (951_782_400_000, "2000-02-29"),
            (951_868_800_000, "2000-03-01"),
            (1_709_164_800_000, "2024-02-29"),
            (1_798_761_599_999, "2026-12-31"),
            (1_798_761_600_000, "2027-01-01"),
        ];
        for (ms, want) in rows {
            assert_eq!(iso_date(ms).unwrap(), want, "{ms}");
        }
        assert_eq!(year_from_ms(1_798_761_600_000).unwrap(), 2027);
    }

    #[test]
    fn no_clock_and_extremes() {
        assert_eq!(year_from_ms(0), Err(Error::ClockUnavailable));
        // The largest timestamp must not panic.
        assert!(year_from_ms(u64::MAX).is_ok());
    }
}
