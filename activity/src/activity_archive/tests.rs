use super::*;

fn store() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE minute_activity(minute INTEGER,date TEXT,app TEXT,keys INTEGER,clicks INTEGER,scrolls INTEGER,active_mask INTEGER,PRIMARY KEY(minute,app));").unwrap();
    conn
}
fn bucket(minute: i64, date: &str, app: &str) -> Bucket {
    Bucket {
        minute,
        date: date.into(),
        app: app.into(),
        keys: 3,
        clicks: 2,
        scrolls: 1,
        active_mask: (1 << 59) | 3,
    }
}
fn insert(conn: &Connection, rows: &[Bucket]) {
    for row in rows {
        conn.execute(
            "INSERT INTO minute_activity VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                row.minute,
                row.date,
                row.app,
                row.keys as i64,
                row.clicks as i64,
                row.scrolls as i64,
                row.active_mask as i64
            ],
        )
        .unwrap();
    }
}
fn all(conn: &Connection, start: &str, end: &str) -> Result<Vec<Bucket>, String> {
    let mut rows = Vec::new();
    visit_range(conn, start, end, |row| {
        rows.push(row);
        Ok(())
    })?;
    Ok(rows)
}
fn equal(actual: &[Bucket], expected: &[Bucket]) {
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn disabled_read_does_not_create_archive_schema() {
    let conn = store();
    let rows = vec![bucket(0, "1970-01-01", "编辑器.exe")];
    insert(&conn, &rows);
    equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
    assert!(!table_exists(&conn).unwrap());
    assert_eq!(
        coverage_start(&conn).unwrap().as_deref(),
        Some("1970-01-01")
    );
}

#[test]
fn one_day_archive_preserves_local_dates_order_and_complete_fields() {
    let mut conn = store();
    let rows = vec![
        bucket(0, "1969-12-31", "a.exe"),
        bucket(0, "1970-01-01", "b.exe"),
        bucket(86340, "1970-01-02", "a.exe"),
        bucket(86400, "1970-01-02", "recent.exe"),
    ];
    insert(&conn, &rows);
    let result = archive_one_day(&mut conn, 1).unwrap().unwrap();
    assert_eq!((result.utc_day, result.rows), (0, 3));
    assert!(result.compressed_bytes < result.uncompressed_bytes);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
    equal(
        &all(&conn, "1970-01-01", "1970-01-01").unwrap(),
        &rows[1..2],
    );
    assert_eq!(
        coverage_start(&conn).unwrap().as_deref(),
        Some("1969-12-31")
    );
    assert!(archive_one_day(&mut conn, 1).unwrap().is_none());
}

#[test]
fn archive_processes_at_most_one_old_day() {
    let mut conn = store();
    insert(
        &conn,
        &[
            bucket(0, "1970-01-01", "a"),
            bucket(86400, "1970-01-02", "b"),
            bucket(172800, "1970-01-03", "c"),
        ],
    );
    assert_eq!(archive_one_day(&mut conn, 2).unwrap().unwrap().utc_day, 0);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(archive_one_day(&mut conn, 2).unwrap().unwrap().utc_day, 1);
    assert!(archive_one_day(&mut conn, 2).unwrap().is_none());
}

#[test]
fn rehydrate_and_later_failed_write_roll_back_to_archive() {
    let mut conn = store();
    let rows = vec![bucket(0, "1970-01-01", "a"), bucket(60, "1970-01-01", "b")];
    insert(&conn, &rows);
    archive_one_day(&mut conn, 1).unwrap();
    {
        let tx = conn.transaction().unwrap();
        rehydrate_days(&tx, [0, 0]).unwrap();
        assert!(tx
            .execute(
                "INSERT INTO minute_activity VALUES(0,'1970-01-01','a',1,1,1,1)",
                []
            )
            .is_err());
    }
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let tx = conn.transaction().unwrap();
    rehydrate_days(&tx, [0]).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
}

#[test]
fn failed_migration_preserves_raw_rows_and_archive_payload() {
    let mut conn = store();
    let rows = vec![bucket(0, "1970-01-01", "a")];
    insert(&conn, &rows);
    conn.execute_batch("CREATE TRIGGER reject_delete BEFORE DELETE ON minute_activity BEGIN SELECT RAISE(ABORT,'reject migration'); END;").unwrap();
    assert!(archive_one_day(&mut conn, 1).is_err());
    equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    conn.execute_batch("DROP TRIGGER reject_delete").unwrap();
    archive_one_day(&mut conn, 1).unwrap();
    conn.execute(
        "UPDATE activity_archive SET payload=?1",
        [b"corrupt".as_slice()],
    )
    .unwrap();
    assert!(all(&conn, "0001-01-01", "9999-12-31").is_err());
    {
        let tx = conn.transaction().unwrap();
        assert!(rehydrate_days(&tx, [0]).is_err());
    }
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn metadata_dates_are_bounded_and_checked_before_range_filtering() {
    for (field, value) in [
        ("min_date", "x".repeat(1024 * 1024)),
        ("max_date", "x".repeat(1024 * 1024)),
        ("min_date", "2026-99-99".into()),
        ("max_date", "2026-99-99".into()),
        ("min_date", "+026-01-01".into()),
        ("max_date", "1970-0-1".into()),
        ("min_date", "1970-01-02".into()),
    ] {
        let mut conn = store();
        insert(&conn, &[bucket(0, "1970-01-01", "a")]);
        archive_one_day(&mut conn, 1).unwrap();
        conn.execute(&format!("UPDATE activity_archive SET {field}=?1"), [&value])
            .unwrap();
        // The requested range cannot hit this UTC day's original dates.
        // Invalid headers must still be reported rather than skipped.
        assert!(
            all(&conn, "2026-12-14", "2026-12-14").is_err(),
            "{field} must be validated before filtering"
        );
        assert!(coverage_start(&conn).is_err());
        {
            let tx = conn.transaction().unwrap();
            assert!(rehydrate_days(&tx, [0]).is_err());
        }
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}

#[test]
fn header_day_version_and_count_are_checked_before_range_filtering() {
    for update in [
        "UPDATE activity_archive SET utc_day=-1",
        "UPDATE activity_archive SET version=2",
        "UPDATE activity_archive SET row_count=0",
        "UPDATE activity_archive SET row_count=100001",
    ] {
        let mut conn = store();
        insert(&conn, &[bucket(0, "1970-01-01", "a")]);
        archive_one_day(&mut conn, 1).unwrap();
        conn.execute_batch(update).unwrap();
        assert!(all(&conn, "2026-12-14", "2026-12-14").is_err());
        assert!(coverage_start(&conn).is_err());
    }
}

#[test]
fn decoder_rejects_corruption_metadata_duplicates_and_size_bombs() {
    let rows = vec![bucket(0, "1970-01-01", "a")];
    let (payload, _, min, max) = pack(&rows, 0).unwrap();
    assert!(unpack(&payload, 0, 2, &min, &max).is_err());
    assert!(unpack(&payload, 1, 1, &min, &max).is_err());
    assert!(unpack(&payload, 0, 1, "1970-01-02", &max).is_err());
    let mut trailing = payload.clone();
    trailing.extend_from_slice(b"extra");
    assert!(unpack(&trailing, 0, 1, &min, &max).is_err());
    let mut damaged = payload;
    let index = damaged.len() - 1;
    damaged[index] ^= 1;
    assert!(unpack(&damaged, 0, 1, &min, &max).is_err());
    assert!(pack(&[rows[0].clone(), rows[0].clone()], 0).is_err());
    let mut compressor = GzEncoder::new(Vec::new(), Compression::fast());
    let chunk = vec![b'x'; 1024 * 1024];
    for _ in 0..33 {
        compressor.write_all(&chunk).unwrap();
    }
    let bomb = compressor.finish().unwrap();
    assert!(unpack(&bomb, 0, 1, &min, &max)
        .unwrap_err()
        .contains("超过大小限制"));
}

#[test]
fn archive_rows_reject_non_canonical_dates() {
    for bad in ["1970-1-1", "1970- 1-01", "+970-01-01"] {
        assert!(
            validate_rows(&[bucket(0, bad, "a")], 0).is_err(),
            "{bad:?} must be rejected"
        );
    }
    assert!(validate_rows(&[bucket(0, "1970-01-01", "a")], 0).is_ok());
}
