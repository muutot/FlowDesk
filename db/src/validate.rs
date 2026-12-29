use super::*;

pub(crate) fn validate_import_count(v: u64) -> Result<u64, String> {
    if v > i64::MAX as u64 {
        Err(format!(
            "Import count {} exceeds the maximum supported value {}",
            v,
            i64::MAX
        ))
    } else {
        Ok(v)
    }
}

pub(crate) fn validate_import_date(date: &str) -> Result<(), String> {
    let b = date.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit());
    if shape_ok && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok() {
        Ok(())
    } else {
        Err(format!("Invalid date '{}': expected YYYY-MM-DD format", date))
    }
}

/// Merge full-day counts with checked addition. Both SQLite and Mongo write
/// u64 counts into i64-backed fields, so every result must stay in range.
pub(crate) fn checked_merge_counts(
    base: &mut HashMap<String, u64>,
    incoming: &HashMap<String, u64>,
    date: &str,
) -> Result<(), String> {
    for (key, value) in incoming {
        let next = base
            .get(key)
            .copied()
            .unwrap_or(0)
            .checked_add(*value)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", key, date))?;
        validate_import_count(next)?;
        base.insert(key.clone(), next);
    }
    Ok(())
}

/// Merge per-app `(keys, clicks)` totals with checked addition. Used by
/// logical-day Merge imports so app statistics follow the same additive
/// contract as per-key counts.
pub(crate) fn checked_merge_app_stats(
    base: &mut HashMap<String, (u64, u64)>,
    incoming: &HashMap<String, (u64, u64)>,
    date: &str,
) -> Result<(), String> {
    for (app, &(keys, clicks)) in incoming {
        let entry = base.entry(app.clone()).or_insert((0, 0));
        let next_keys = entry
            .0
            .checked_add(keys)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", app, date))?;
        let next_clicks = entry
            .1
            .checked_add(clicks)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", app, date))?;
        validate_import_count(next_keys)?;
        validate_import_count(next_clicks)?;
        *entry = (next_keys, next_clicks);
    }
    Ok(())
}
