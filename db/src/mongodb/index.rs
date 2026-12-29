use super::*;

/// Index specifications required by the backend: `(collection, keys, unique)`.
/// Pure data so offline tests can assert every collection and uniqueness flag.
pub(super) fn required_index_specs(collection_name: &str, secure: bool) -> Vec<(String, Document, bool)> {
    let mut specs = vec![
        (
            format!("{}_summary", collection_name),
            doc! { "date": 1 },
            true,
        ),
        (
            format!("{}_app", collection_name),
            doc! { "date": 1, "app": 1 },
            true,
        ),
        (
            format!("{}_app_secure", collection_name),
            doc! { "device_id": 1, "date": 1 },
            true,
        ),
        (
            format!("{}_app_secure", collection_name),
            doc! { "date": 1 },
            false,
        ),
    ];
    if secure {
        specs.push((
            collection_name.to_string(),
            doc! { "device_id": 1, "date": 1 },
            true,
        ));
        specs.push((collection_name.to_string(), doc! { "date": 1 }, false));
    }
    specs
}

/// Merge duplicate summary rows (same `date`, different `_id`) by per-component
/// maximum before creating the unique date index. Returns the surviving rows
/// that had duplicates (with their merged values) to update, and the duplicate
/// ids to delete.
pub(super) fn merge_duplicate_summary_rows(
    entries: Vec<(ObjectId, String, u64, u64)>,
) -> (Vec<(ObjectId, u64, u64)>, Vec<ObjectId>) {
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, (ObjectId, u64, u64)> = HashMap::new();
    let mut duplicate_dates: HashSet<String> = HashSet::new();
    let mut duplicates: Vec<ObjectId> = Vec::new();
    for (id, date, kps, cps) in entries {
        match merged.get_mut(&date) {
            Some((_, kept_kps, kept_cps)) => {
                *kept_kps = (*kept_kps).max(kps);
                *kept_cps = (*kept_cps).max(cps);
                duplicate_dates.insert(date.clone());
                duplicates.push(id);
            }
            None => {
                order.push(date.clone());
                merged.insert(date, (id, kps, cps));
            }
        }
    }
    let mut updated = Vec::with_capacity(duplicate_dates.len());
    for date in order {
        if let Some((id, kps, cps)) = merged.remove(&date) {
            if duplicate_dates.contains(&date) {
                updated.push((id, kps, cps));
            }
        }
    }
    (updated, duplicates)
}

/// Update document that replaces a day's peak summary (no MAX), used by
/// full-day batch sync/compensation so a lowered peak is preserved.
pub(super) fn summary_replace_update(peaks: (u64, u64)) -> Document {
    doc! {
        "$set": {
            "peak_kps": peaks.0 as i64,
            "peak_cps": peaks.1 as i64,
        }
    }
}
