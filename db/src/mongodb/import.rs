use super::*;

/// Parse the `records` field of an export (nested date object or flat array)
/// into a date -> key-count map, validating every count and date up front.
pub(super) fn parse_import_records(
    value: &serde_json::Value,
) -> Result<HashMap<String, HashMap<String, u64>>, String> {
    let map = match value.get("records") {
        Some(serde_json::Value::Object(obj)) => {
            let mut map = HashMap::new();
            for (date, data_value) in obj {
                let data: HashMap<String, u64> = serde_json::from_value(data_value.clone())
                    .map_err(|e| format!("Invalid counts for '{}': {}", date, e))?;
                for count in data.values() {
                    validate_import_count(*count)?;
                }
                map.insert(date.clone(), data);
            }
            map
        }
        Some(serde_json::Value::Array(arr)) => {
            let mut map: HashMap<String, HashMap<String, u64>> = HashMap::new();
            for item in arr {
                let key = item["key"].as_str().map(String::from);
                let raw_count = item["count"].as_u64().ok_or_else(|| {
                    format!("Invalid count for '{:?}': expected a non-negative integer", key)
                })?;
                let count = validate_import_count(raw_count)?;
                let date = item["date"].as_str().map(String::from);
                if let (Some(date), Some(key)) = (date, key) {
                    map.entry(date).or_default().insert(key, count);
                }
            }
            map
        }
        _ => {
            return Err(
                "Import JSON 'records' must be an object (nested) or array (flat)".to_string(),
            );
        }
    };
    for date in map.keys() {
        validate_import_date(date)?;
    }
    Ok(map)
}

/// Build the full set of plaintext day documents for an import. All counts
/// are validated/merged here, before any network mutation, so a failure can
/// never leave previously stored days deleted.
pub(super) fn build_plaintext_import_docs(
    records_map: &HashMap<String, HashMap<String, u64>>,
    mut existing_map: HashMap<String, HashMap<String, u64>>,
    mode: ImportMode,
) -> Result<Vec<(String, Document)>, String> {
    let mut docs = Vec::with_capacity(records_map.len());
    for (date, incoming) in records_map {
        let merged = match mode {
            ImportMode::Overwrite => incoming.clone(),
            ImportMode::Merge => {
                let mut merged = existing_map.remove(date.as_str()).unwrap_or_default();
                checked_merge_counts(&mut merged, incoming, date)?;
                merged
            }
        };
        let mut stats = Document::new();
        for (label, count) in merged {
            if let Some(col) = label_to_column(&label) {
                stats.insert(col.into_owned(), count as i64);
            }
        }
        docs.push((date.clone(), doc! { "_id": date, "stats": stats }));
    }
    Ok(docs)
}
