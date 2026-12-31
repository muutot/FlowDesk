use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use rusqlite::Connection;

use flowdesk_common::config::SqliteConfig;
use flowdesk_log::{tdebug, terror, tinfo, twarn};
use flowdesk_common::slots::{column_to_label, is_data_column, label_to_column};

use super::{
    checked_merge_counts, update_export_progress, validate_import_count, validate_import_date,
    write_json_str, BackendType, DatabaseBackend, ExportProgress, ImportFailure, ImportMode,
};

mod backend;
mod schema;
mod migrations;
mod read;
mod write;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use schema::*;
#[allow(unused_imports)]
use migrations::*;
#[allow(unused_imports)]
use read::*;
#[allow(unused_imports)]
use write::*;
#[allow(unused_imports)]
use backend::*;

pub struct SqliteBackend {
    conn: Connection,
    path: String,
    pub(crate) table_name: String,
    /// Data columns (`c{N}` / `m{N}`) that currently have a physical column in
    /// the table. Kept in sync lazily via [`SqliteBackend::ensure_columns`].
    known_columns: RefCell<HashSet<String>>,
    /// Ordered physical data columns. Rebuilds `cache` whenever it changes.
    data_cols: RefCell<Vec<String>>,
    cache: RefCell<ColumnCache>,
}

/// Validate a configured SQLite table name with the same rules
/// [`SqliteBackend::new`] enforces before it panics during startup, so the
/// config editor can reject a bad name before writing it. Besides the
/// identifier rules, the name must be usable unquoted in `CREATE TABLE`:
/// SQLite rejects many reserved keywords there and reserves the `sqlite_`
/// prefix, so an in-memory statement check mirrors the schema creation that
/// would otherwise fail on the next launch.
pub fn validate_table_name(name: &str) -> Result<(), String> {
    validate_identifier(name, "table name")?;
    if name.len() >= 7 && name[..7].eq_ignore_ascii_case("sqlite_") {
        return Err("SQLite table name cannot start with the reserved 'sqlite_' prefix".into());
    }
    let conn = Connection::open_in_memory()
        .map_err(|e| format!("SQLite table name validation failed: {e}"))?;
    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {name} (date TEXT PRIMARY KEY)"
    ))
    .map_err(|e| format!("SQLite table name '{name}' is not usable in CREATE TABLE: {e}"))?;
    Ok(())
}

impl SqliteBackend {
    pub fn new(cfg: &SqliteConfig) -> Self {
        validate_table_name(&cfg.table).unwrap_or_else(|e| panic!("{}", e));
        let conn = Connection::open(&cfg.path)
            .unwrap_or_else(|e| panic!("数据库 {} 打开失败：{e}", cfg.path));
        crate::storage::verify_writable(&conn, &cfg.path).unwrap_or_else(|e| panic!("{e}"));
        conn.execute_batch("PRAGMA journal_mode=WAL")
            .expect("Failed to set WAL mode");
        conn.execute_batch("PRAGMA synchronous=NORMAL")
            .expect("Failed to set synchronous mode");
        // Match ActivityStore: category CRUD can land while a 30s rollover
        // flush holds the write lock; without this the app would hit an
        // immediate SQLITE_BUSY instead of waiting.
        conn.execute_batch("PRAGMA busy_timeout=5000")
            .expect("Failed to set busy timeout");
        let table_name = cfg.table.clone();
        let backend = Self {
            conn,
            path: cfg.path.clone(),
            table_name,
            known_columns: RefCell::new(HashSet::new()),
            data_cols: RefCell::new(Vec::new()),
            cache: RefCell::new(ColumnCache::default()),
        };
        backend.init_db();
        backend
    }
}
