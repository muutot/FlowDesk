#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn backend_type_rejects_unknown_values() {
    assert_eq!(BackendType::from_str("SQLite"), Ok(BackendType::Sqlite));
    assert_eq!(BackendType::from_str("mongo"), Ok(BackendType::MongoDb));
    assert!(BackendType::from_str("MongoDb-legacy").is_err());
}

#[test]
pub(super) fn import_mode_rejects_unknown_values() {
    assert_eq!(ImportMode::from_str("overwrite"), Ok(ImportMode::Overwrite));
    assert_eq!(
        ImportMode::from_str("\u{53e0}\u{52a0}"),
        Ok(ImportMode::Merge)
    );
    assert_eq!(
        ImportMode::from_str("\u{53e0}\u{52a0}"),
        Ok(ImportMode::Merge)
    );
    // A typo must NOT silently become the destructive Overwrite mode.
    assert!(ImportMode::from_str("mergr").is_err());
    assert!(ImportMode::from_str("").is_err());
}

#[test]
pub(super) fn checked_merge_counts_rejects_overflow_and_out_of_range() {
    let mut counts = HashMap::from([("a".to_string(), 1u64)]);
    assert!(checked_merge_counts(
        &mut counts,
        &HashMap::from([("a".to_string(), 2)]),
        "2024-01-01"
    )
    .is_ok());
    assert_eq!(counts.get("a"), Some(&3));
    assert!(checked_merge_counts(
        &mut counts,
        &HashMap::from([("a".to_string(), i64::MAX as u64)]),
        "2024-01-01",
    )
    .is_err());
    assert_eq!(counts.get("a"), Some(&3));
}
