//! Strict `YYYY-MM-DD` calendar date parsing shared by every data entry point.

use chrono::{Datelike, NaiveDate};

/// Parse a canonical ten-character `YYYY-MM-DD` date in years 0001–9999.
/// Chrono alone accepts one-digit months/days, signed years and spaces, which
/// break the lexicographic date keys used by range queries and archives.
pub fn parse_canonical_date(value: &str) -> Option<NaiveDate> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return None;
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    (1..=9999).contains(&date.year()).then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_canonical_calendar_days() {
        assert_eq!(
            parse_canonical_date("2024-02-29").unwrap().to_string(),
            "2024-02-29"
        );
        assert_eq!(
            parse_canonical_date("0001-01-01").unwrap().to_string(),
            "0001-01-01"
        );
        assert_eq!(
            parse_canonical_date("9999-12-31").unwrap().to_string(),
            "9999-12-31"
        );
        for bad in [
            "2026-1-5",
            "2026-01-5",
            "2026- 1-05",
            "+026-01-05",
            "+2026-01-05",
            "2026-01-05T00:00:00",
            "2023-02-29",
            "2026-02-30",
            "0000-01-01",
            "bad",
        ] {
            assert!(parse_canonical_date(bad).is_none(), "{bad:?} must be rejected");
        }
    }
}
