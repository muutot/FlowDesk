//! Verify actual SQLite write access before starting a collector. An open
//! connection/SELECT/WAL pragma alone can succeed on a read-only database.

/// Produce a single, consistent copy of an existing SQLite database.
///
/// Copying the main file together with its `-wal`/`-shm` sidecars byte-for-byte
/// is unsafe: a stale WAL carries an old `db_size`/change-counter fingerprint
/// and can replay old frames over a newer main file on the next open. Opening
/// the source read-only and using `VACUUM INTO` folds any committed WAL content
/// into one static image with no sidecars, and never modifies the source.
pub fn copy_database_consistently(
    source: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), String> {
    let source_str = source.to_string_lossy();
    let target_str = target.to_string_lossy().replace('\'', "''");
    let conn = rusqlite::Connection::open_with_flags(
        source,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| format!("无法以只读方式打开 {source_str}：{e}"))?;
    conn.execute_batch(&format!("VACUUM INTO '{target_str}'"))
        .map_err(|e| format!("无法迁移 {source_str}：{e}"))?;
    Ok(())
}

pub fn verify_writable(conn: &rusqlite::Connection, path: &str) -> Result<(), String> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| format!("数据库 {path} 无法读取版本：{e}"))?;
    let transaction = conn
        .unchecked_transaction()
        .map_err(|e| format!("数据库 {path} 无法开始写入检查：{e}"))?;
    // Rewriting the same header value forces a real write, but the transaction
    // is rolled back. No test table or permanent metadata is left behind.
    transaction.execute_batch(&format!("PRAGMA user_version={version}"))
        .map_err(|e| format!("数据库 {path} 不可写：{e}。请检查目录权限和进程完整性级别；不会清空或替换已有数据库。"))?;
    transaction
        .rollback()
        .map_err(|e| format!("数据库 {path} 写入检查回滚失败：{e}"))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consistent_copy_folds_wal_and_leaves_no_sidecar() {
        let dir = std::env::temp_dir().join(format!("km-wal-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.sqlite");
        let dst = dir.join("dst.sqlite");
        // Source in WAL mode; keep the writer open so the new row lives in WAL.
        let writer = rusqlite::Connection::open(&src).unwrap();
        writer
            .execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(n INTEGER); INSERT INTO t VALUES(42);")
            .unwrap();
        copy_database_consistently(&src, &dst).unwrap();
        // Target has committed WAL content and no sidecar of its own.
        let d = rusqlite::Connection::open(&dst).unwrap();
        let n: i64 = d.query_row("SELECT n FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 42, "consistent copy must include committed WAL content");
        drop(d);
        assert!(!dir.join("dst.sqlite-wal").exists(), "target must not inherit a WAL sidecar");
        // The source is untouched: its WAL is still there and its data intact.
        assert!(dir.join("src.sqlite-wal").exists(), "source WAL must remain intact");
        let n: i64 = writer.query_row("SELECT n FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 42);
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_preserves_schema_data_and_user_version() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA user_version=17; CREATE TABLE data(n); INSERT INTO data VALUES(4)")
            .unwrap();
        verify_writable(&c, ":memory:").unwrap();
        assert_eq!(
            c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            17
        );
        assert_eq!(
            c.query_row("SELECT n FROM data", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
    #[test]
    fn rejects_readonly_before_collection_starts() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA query_only=ON").unwrap();
        assert!(verify_writable(&c, "read-only.sqlite")
            .unwrap_err()
            .contains("不可写"));
    }
}
