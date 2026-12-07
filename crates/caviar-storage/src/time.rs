//! Timestamp and UUID encoding used in every table.
//!
//! Timestamps are stored as fixed-width RFC 3339 UTC strings with microseconds
//! (`2026-01-02T03:04:05.123456Z`) so lexicographic order equals chronological order and
//! SQL comparisons like `next_run_at <= ?` work on the text column.

use chrono::{DateTime, NaiveDate, SecondsFormat, SubsecRound, Utc};
use uuid::Uuid;

use crate::StorageError;

/// Current time at the stored precision (microseconds), so values read back from the
/// database compare equal to the ones written.
pub fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

pub fn fmt_ts(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub fn parse_ts(column: &'static str, raw: &str) -> Result<DateTime<Utc>, StorageError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|ts| ts.with_timezone(&Utc))
        .map_err(|e| StorageError::corrupt(column, format!("{raw:?}: {e}")))
}

pub fn parse_opt_ts(
    column: &'static str,
    raw: Option<String>,
) -> Result<Option<DateTime<Utc>>, StorageError> {
    raw.map(|raw| parse_ts(column, &raw)).transpose()
}

pub fn parse_uuid(column: &'static str, raw: &str) -> Result<Uuid, StorageError> {
    Uuid::parse_str(raw).map_err(|e| StorageError::corrupt(column, format!("{raw:?}: {e}")))
}

/// Calendar dates are stored as `YYYY-MM-DD`, which also sorts chronologically.
pub fn fmt_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn parse_date(column: &'static str, raw: &str) -> Result<NaiveDate, StorageError> {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|e| StorageError::corrupt(column, format!("{raw:?}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn timestamps_roundtrip_and_sort_lexicographically() {
        let a = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let b = a + chrono::Duration::microseconds(1);
        let c = Utc.with_ymd_and_hms(2026, 11, 2, 3, 4, 5).unwrap();
        assert_eq!(fmt_ts(a), "2026-01-02T03:04:05.000000Z");
        assert_eq!(parse_ts("t", &fmt_ts(b)).unwrap(), b);
        assert!(fmt_ts(a) < fmt_ts(b) && fmt_ts(b) < fmt_ts(c));
        assert!(parse_ts("t", "yesterday").is_err());
    }
}
