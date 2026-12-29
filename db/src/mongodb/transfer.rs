use super::*;

/// Build the date-range filter for exports. Single-sided ranges must still
/// filter: the previous both-some check silently exported the whole database
/// when only `start` or only `end` was provided.
pub(super) fn export_date_filter(field: &str, start_date: Option<&str>, end_date: Option<&str>) -> Document {
    let mut range = Document::new();
    if let Some(start) = start_date {
        range.insert("$gte", start);
    }
    if let Some(end) = end_date {
        range.insert("$lte", end);
    }
    if range.is_empty() {
        return Document::new();
    }
    let mut filter = Document::new();
    filter.insert(field, range);
    filter
}
