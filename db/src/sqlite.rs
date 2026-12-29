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

fn validate_identifier(name: &str, label: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(format!("SQLite {} must not be empty", label));
    }
    if name.len() > 64 {
        return Err(format!("SQLite {} '{}' exceeds 64 characters", label, name));
    }
    let Some(first) = name.chars().next() else {
        return Err(format!("SQLite {} '{}' has no characters", label, name));
    };
    if !first.is_ascii_alphabetic() && first != '_' {
        return Err(format!(
            "SQLite {} '{}' must start with a letter or underscore",
            label, name
        ));
    }
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() && c != '_' {
            return Err(format!(
                "SQLite {} '{}' contains invalid character '{}'",
                label, name, c
            ));
        }
    }
    Ok(())
}

/// Precomputed, immutable query metadata derived from the physical columns.
/// Rebuilt only when the column set changes (rare — a new unknown key/button),
/// then cloned by the Arc for the price of one atomic increment per query.
#[derive(Default, Clone)]
struct ColumnCache {
    columns: Arc<Vec<String>>,
    /// `c1, c2, ...` fragment reused by every SELECT.
    col_list: Arc<str>,
    /// `SUM(c1), SUM(c2), ...` fragment for range aggregation.
    sum_list: Arc<str>,
    /// Column -> label resolved once, so reads avoid a global HashMap lookup
    /// per column per row.
    labels: Arc<Vec<Option<String>>>,
}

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

impl SqliteBackend {
    pub fn new(cfg: &SqliteConfig) -> Self {
        validate_identifier(&cfg.table, "table name").unwrap_or_else(|e| panic!("{}", e));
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

    /// Column names of the main stats table (in declared order).
    fn table_columns(&self) -> Vec<String> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("PRAGMA table_info({})", self.table_name))
            .expect("Failed to prepare pragma");
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .expect("Failed to query pragma")
            .filter_map(|r| r.ok())
            .collect();
        cols
    }

    /// Rebuild the derived query cache from the current column list. Called
    /// only on schema load and when a new column is added.
    fn rebuild_cache(&self) {
        let cols = self.data_cols.borrow();
        let mut cache = self.cache.borrow_mut();
        cache.columns = Arc::new(cols.clone());
        cache.col_list = Arc::from(cols.join(", "));
        let sums: Vec<String> = cols.iter().map(|c| format!("SUM({c})")).collect();
        cache.sum_list = Arc::from(sums.join(", "));
        cache.labels = Arc::new(cols.iter().map(|c| column_to_label(c)).collect::<Vec<_>>());
    }

    /// Cheap clone of the precomputed query metadata (one atomic per Arc).
    fn column_cache(&self) -> ColumnCache {
        self.cache.borrow().clone()
    }

    /// Ordered list of physical data columns (`c{N}` / `m{N}`), in
    /// table-definition order. Used as the single source of truth for reading
    /// wide rows by index.
    fn data_columns(&self) -> Vec<String> {
        self.data_cols.borrow().clone()
    }

    fn create_wide_table(&self) {
        let sql = format!(
            "CREATE TABLE IF NOT EXISTS {} (date TEXT PRIMARY KEY)",
            self.table_name
        );
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create wide table");
    }

    fn init_db(&self) {
        tinfo!("sqlite", "Checking database table structure...");

        let exists: bool = {
            let mut stmt = self
                .conn
                .prepare_cached(
                    "SELECT COUNT(*) FROM sqlite_master \
                     WHERE type='table' AND name=?1",
                )
                .expect("Failed to prepare schema check");
            stmt.query_row([&self.table_name], |row| row.get::<_, i64>(0))
                .unwrap_or(0)
                > 0
        };

        if !exists {
            self.create_wide_table();
        }
        // Legacy tables must be migrated before any read/write: a long-format
        // `data` JSON blob or the v2.x flat `(date, key, count)` layout leaves
        // wide-table reads empty and `ON CONFLICT(date)` writes failing.
        // Migration is transactional and keeps a backup table of the original
        // rows.
        if let Err(err) = self.migrate_legacy_schema() {
            panic!(
                "SQLite 旧版日统计表迁移失败（表 {}）：{}",
                self.table_name, err
            );
        }

        self.load_known_columns();
        self.init_summary_table();
        self.init_app_stats_table();
        self.init_mirror_table();
        tinfo!("sqlite", "Database initialization complete.");
    }

    fn migrate_legacy_schema(&self) -> Result<(), String> {
        let columns = self.table_columns();
        let has_data = columns.iter().any(|c| c.eq_ignore_ascii_case("data"));
        if !has_data {
            let has_key = columns.iter().any(|c| c.eq_ignore_ascii_case("key"));
            let has_count = columns.iter().any(|c| c.eq_ignore_ascii_case("count"));
            if has_key && has_count {
                twarn!(
                    "sqlite",
                    "检测到 v2.x 扁平日统计表（date/key/count），正在事务内迁移到宽表并保留备份表。"
                );
                return self.rebuild_legacy_flat_table();
            }
            return Ok(());
        }
        let wide_columns: Vec<String> = columns
            .iter()
            .filter(|c| is_data_column(c))
            .cloned()
            .collect();
        if !wide_columns.is_empty() {
            let sql = format!("ALTER TABLE {} DROP COLUMN data", self.table_name);
            match self.conn.execute_batch(&sql) {
                Ok(()) => {
                    tinfo!(
                        "sqlite",
                        "Dropped legacy 'data' column from '{}'.",
                        self.table_name
                    );
                    return Ok(());
                }
                Err(err) => {
                    twarn!(
                        "sqlite",
                        "直接移除旧版 data 列失败（{}），改用事务重建表迁移。",
                        err
                    );
                }
            }
        }
        if wide_columns.is_empty() {
            twarn!(
                "sqlite",
                "检测到旧版长格式数据库（仅含 data 列），正在事务内迁移到宽表并保留备份表。"
            );
        }
        self.rebuild_legacy_table(&wide_columns)
    }

    /// Rebuild a legacy table that contains `data` into the wide layout inside
    /// one transaction: rename the old table to `<table>_legacy_backup`, create
    /// the wide schema, parse every legacy JSON map (validating counts), copy
    /// rows, then commit. Any parse/validation error rolls back so startup can
    /// report an actionable error without leaving a half-migrated schema.
    fn rebuild_legacy_table(&self, wide_columns: &[String]) -> Result<(), String> {
        let backup_table = format!("{}_legacy_backup", self.table_name);
        let backup_exists: bool = self
            .conn
            .prepare_cached(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            )
            .map_err(|e| e.to_string())?
            .query_row([&backup_table], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            > 0;
        if backup_exists {
            return Err(format!(
                "备份表 {} 已存在，拒绝覆盖；请先手动检查旧版数据",
                backup_table
            ));
        }

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("开始迁移事务失败：{e}"))?;

        let mut all_columns: Vec<String> = wide_columns.to_vec();
        let select_cols = if wide_columns.is_empty() {
            "date, data".to_string()
        } else {
            format!("date, data, {}", wide_columns.join(", "))
        };
        let mut rows: Vec<(String, HashMap<String, i64>)> = Vec::new();
        {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT {} FROM {}",
                    select_cols, self.table_name
                ))
                .map_err(|e| format!("读取旧版表失败：{e}"))?;
            let mut query = stmt
                .query([])
                .map_err(|e| format!("查询旧版表失败：{e}"))?;
            while let Some(row) = query.next().map_err(|e| format!("读取旧版行失败：{e}"))? {
                let date: String = row
                    .get(0)
                    .map_err(|e| format!("旧版日期列无效：{e}"))?;
                let raw_data: Option<String> = row
                    .get(1)
                    .map_err(|e| format!("旧版 {} 的 data 列无效：{e}", date))?;
                let legacy_text = raw_data.unwrap_or_else(|| "{}".to_string());
                let legacy: HashMap<String, u64> = serde_json::from_str(&legacy_text)
                    .map_err(|e| format!("旧版日统计 {} 的 data JSON 无效：{}", date, e))?;
                let mut values: HashMap<String, i64> = HashMap::new();
                for (index, column) in wide_columns.iter().enumerate() {
                    let value: i64 = row
                        .get(2 + index)
                        .map_err(|e| format!("旧版 {} 的 {} 列无效：{}", date, column, e))?;
                    if value > 0 {
                        values.insert(column.clone(), value);
                    }
                }
                for (label, count) in legacy {
                    validate_import_count(count)
                        .map_err(|e| format!("旧版日统计 {}（{}）：{}", date, label, e))?;
                    let Some(column) = label_to_column(&label) else {
                        twarn!(
                            "sqlite",
                            "旧版日统计 {} 的标签 '{}' 无法映射到宽表列，已跳过",
                            date,
                            label
                        );
                        continue;
                    };
                    let column = column.into_owned();
                    if !all_columns.contains(&column) {
                        all_columns.push(column.clone());
                    }
                    let value = i64::try_from(count)
                        .map_err(|_| format!("旧版日统计 {} 的计数超出范围", date))?;
                    if value > 0 {
                        values
                            .entry(column)
                            .and_modify(|current| *current = (*current).max(value))
                            .or_insert(value);
                    }
                }
                rows.push((date, values));
            }
        }

        tx.execute_batch(&format!(
            "ALTER TABLE {} RENAME TO {}",
            self.table_name, backup_table
        ))
        .map_err(|e| format!("重命名旧版表失败：{e}"))?;

        let mut create_sql = format!("CREATE TABLE {} (date TEXT PRIMARY KEY", self.table_name);
        for column in &all_columns {
            create_sql.push_str(&format!(", {} INTEGER NOT NULL DEFAULT 0", column));
        }
        create_sql.push(')');
        tx.execute_batch(&create_sql)
            .map_err(|e| format!("创建宽表失败：{e}"))?;

        if all_columns.is_empty() {
            let mut insert = tx
                .prepare(&format!(
                    "INSERT INTO {} (date) VALUES (?1)",
                    self.table_name
                ))
                .map_err(|e| format!("准备迁移写入失败：{e}"))?;
            for (date, _) in &rows {
                insert
                    .execute([date])
                    .map_err(|e| format!("迁移日期 {} 失败：{e}", date))?;
            }
        } else {
            let placeholders = (0..=all_columns.len())
                .map(|i| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let mut insert = tx
                .prepare(&format!(
                    "INSERT INTO {} (date, {}) VALUES ({})",
                    self.table_name,
                    all_columns.join(", "),
                    placeholders
                ))
                .map_err(|e| format!("准备迁移写入失败：{e}"))?;
            for (date, values) in &rows {
                let mut bind: Vec<rusqlite::types::Value> =
                    Vec::with_capacity(all_columns.len() + 1);
                bind.push(rusqlite::types::Value::Text(date.clone()));
                for column in &all_columns {
                    bind.push(rusqlite::types::Value::Integer(
                        values.get(column).copied().unwrap_or(0),
                    ));
                }
                insert
                    .execute(rusqlite::params_from_iter(bind.iter()))
                    .map_err(|e| format!("迁移日期 {} 失败：{e}", date))?;
            }
        }
        tx.commit().map_err(|e| format!("提交迁移事务失败：{e}"))?;
        tinfo!(
            "sqlite",
            "Legacy table '{}' migrated: {} rows, {} columns; original kept as '{}'.",
            self.table_name,
            rows.len(),
            all_columns.len(),
            backup_table
        );
        Ok(())
    }

    /// Migrate a v2.x flat table `(date, key, count)` into the wide layout
    /// inside one transaction: validate every row, normalize historical label
    /// aliases to wide-table columns, aggregate per date with overflow checks,
    /// rename the original table to `<table>_legacy_backup`, create the wide
    /// schema, write the aggregated rows, then commit. Any invalid row rolls
    /// back so startup can report an actionable error without touching either
    /// table.
    fn rebuild_legacy_flat_table(&self) -> Result<(), String> {
        let backup_table = format!("{}_legacy_backup", self.table_name);
        let backup_exists: bool = self
            .conn
            .prepare_cached(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            )
            .map_err(|e| e.to_string())?
            .query_row([&backup_table], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            > 0;
        if backup_exists {
            return Err(format!(
                "备份表 {} 已存在，拒绝覆盖；请先手动检查旧版数据",
                backup_table
            ));
        }

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("开始迁移事务失败：{e}"))?;

        let mut all_columns: Vec<String> = Vec::new();
        let mut rows: HashMap<String, HashMap<String, u64>> = HashMap::new();
        {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT date, \"key\", \"count\" FROM {} ORDER BY date, \"key\"",
                    self.table_name
                ))
                .map_err(|e| format!("读取旧版扁平日统计表失败：{e}"))?;
            let mut query = stmt
                .query([])
                .map_err(|e| format!("查询旧版扁平日统计表失败：{e}"))?;
            while let Some(row) = query
                .next()
                .map_err(|e| format!("读取旧版扁平日统计行失败：{e}"))?
            {
                let date: Option<String> = row
                    .get(0)
                    .map_err(|e| format!("旧版扁平日统计日期列无效：{e}"))?;
                let date = date.ok_or_else(|| "旧版扁平日统计存在空日期".to_string())?;
                validate_import_date(&date)
                    .map_err(|e| format!("旧版扁平日统计日期无效：{e}"))?;
                let label: Option<String> = row
                    .get(1)
                    .map_err(|e| format!("旧版扁平日统计 {} 的 key 列无效：{e}", date))?;
                let label = label.ok_or_else(|| format!("旧版扁平日统计 {} 存在空 key", date))?;
                let raw_count: Option<i64> = row
                    .get(2)
                    .map_err(|e| format!("旧版扁平日统计 {}（{}）的 count 列无效：{e}", date, label))?;
                let raw_count = raw_count
                    .ok_or_else(|| format!("旧版扁平日统计 {}（{}）的 count 为空", date, label))?;
                let count = u64::try_from(raw_count).map_err(|_| {
                    format!(
                        "旧版扁平日统计 {}（{}）的计数无效：{}",
                        date, label, raw_count
                    )
                })?;
                validate_import_count(count)
                    .map_err(|e| format!("旧版扁平日统计 {}（{}）：{}", date, label, e))?;
                let Some(column) = label_to_column(&label) else {
                    return Err(format!(
                        "旧版扁平日统计 {} 的标签 '{}' 无法映射到宽表列",
                        date, label
                    ));
                };
                let column = column.into_owned();
                if !all_columns.contains(&column) {
                    all_columns.push(column.clone());
                }
                let entry = rows.entry(date.clone()).or_default();
                let mut incoming = HashMap::new();
                incoming.insert(column, count);
                checked_merge_counts(entry, &incoming, &date)
                    .map_err(|e| format!("旧版扁平日统计 {}（{}）聚合失败：{}", date, label, e))?;
            }
        }

        tx.execute_batch(&format!(
            "ALTER TABLE {} RENAME TO {}",
            self.table_name, backup_table
        ))
        .map_err(|e| format!("重命名旧版表失败：{e}"))?;

        let mut create_sql = format!("CREATE TABLE {} (date TEXT PRIMARY KEY", self.table_name);
        for column in &all_columns {
            create_sql.push_str(&format!(", {} INTEGER NOT NULL DEFAULT 0", column));
        }
        create_sql.push(')');
        tx.execute_batch(&create_sql)
            .map_err(|e| format!("创建宽表失败：{e}"))?;

        let mut dates: Vec<String> = rows.keys().cloned().collect();
        dates.sort();
        if all_columns.is_empty() {
            let mut insert = tx
                .prepare(&format!(
                    "INSERT INTO {} (date) VALUES (?1)",
                    self.table_name
                ))
                .map_err(|e| format!("准备迁移写入失败：{e}"))?;
            for date in &dates {
                insert
                    .execute([date])
                    .map_err(|e| format!("迁移日期 {} 失败：{e}", date))?;
            }
        } else {
            let placeholders = (0..=all_columns.len())
                .map(|i| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let mut insert = tx
                .prepare(&format!(
                    "INSERT INTO {} (date, {}) VALUES ({})",
                    self.table_name,
                    all_columns.join(", "),
                    placeholders
                ))
                .map_err(|e| format!("准备迁移写入失败：{e}"))?;
            for date in &dates {
                let values = rows.get(date.as_str()).expect("migrated flat row");
                let mut bind: Vec<rusqlite::types::Value> =
                    Vec::with_capacity(all_columns.len() + 1);
                bind.push(rusqlite::types::Value::Text(date.clone()));
                for column in &all_columns {
                    let value = values.get(column).copied().unwrap_or(0);
                    let value = i64::try_from(value)
                        .map_err(|_| format!("迁移日期 {} 的计数超出范围", date))?;
                    bind.push(rusqlite::types::Value::Integer(value));
                }
                insert
                    .execute(rusqlite::params_from_iter(bind.iter()))
                    .map_err(|e| format!("迁移日期 {} 失败：{e}", date))?;
            }
        }
        tx.commit().map_err(|e| format!("提交迁移事务失败：{e}"))?;
        tinfo!(
            "sqlite",
            "Legacy flat table '{}' migrated: {} rows, {} columns; original kept as '{}'.",
            self.table_name,
            rows.len(),
            all_columns.len(),
            backup_table
        );
        Ok(())
    }

    /// Populate `known_columns` from the physical table schema.
    fn load_known_columns(&self) {
        let mut set = self.known_columns.borrow_mut();
        let mut cols = self.data_cols.borrow_mut();
        set.clear();
        cols.clear();
        for c in self.table_columns() {
            if is_data_column(&c) {
                set.insert(c.clone());
                cols.push(c);
            }
        }
        drop(cols);
        drop(set);
        self.rebuild_cache();
    }

    /// Ensure a `cN`/`mN` column exists for every name in `cols`. New columns
    /// are appended with `INTEGER NOT NULL DEFAULT 0` so a missing column
    /// reads as 0.
    ///
    /// `cols` may contain duplicate names (callers such as JSON import push a
    /// column once per date), and the in-memory `known_columns` cache can lag
    /// the physical schema (e.g. columns created by a previously aborted run).
    /// Both are handled here so `ALTER TABLE` is never issued for a column
    /// that already exists.
    fn ensure_columns(&self, cols: &[String]) {
        let mut to_add: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        {
            let set = self.known_columns.borrow();
            for c in cols {
                if !set.contains(c) && seen.insert(c.clone()) {
                    to_add.push(c.clone());
                }
            }
        }
        if to_add.is_empty() {
            return;
        }
        for col in to_add {
            {
                let set = self.known_columns.borrow();
                if set.contains(&col) {
                    continue;
                }
            }
            let sql = format!(
                "ALTER TABLE {} ADD COLUMN {} INTEGER NOT NULL DEFAULT 0",
                self.table_name, col
            );
            match self.conn.execute_batch(&sql) {
                Ok(()) => {
                    self.known_columns.borrow_mut().insert(col.clone());
                    self.data_cols.borrow_mut().push(col);
                    self.rebuild_cache();
                }
                Err(e) if e.to_string().contains("duplicate column") => {
                    // Another process (e.g. a crashed prior run) already added
                    // this column; the cache is simply stale. Re-sync instead
                    // of panicking.
                    self.load_known_columns();
                }
                Err(e) => {
                    // Degrade instead of panicking: the follow-up INSERT will
                    // fail with a clear error, which callers log. Panicking
                    // here would kill the process and skip the final save.
                    terror!("sqlite", "Failed to add column {}: {}", col, e);
                }
            }
        }
    }

    /// Convert an app-level label map into ordered (column, count) pairs,
    /// dropping any label that has no column (should not happen for
    /// app-generated labels).
    fn map_to_columns(data: &HashMap<String, u64>) -> Vec<(String, u64)> {
        let mut out = Vec::with_capacity(data.len());
        for (label, &count) in data {
            match label_to_column(label) {
                Some(col) => out.push((col.into_owned(), count)),
                None => twarn!("sqlite", "Skipping unmappable label '{}'", label),
            }
        }
        out
    }

    /// Add physical columns before opening a data transaction. Include every
    /// existing data column in the replacement so omitted keys become zero.
    fn snapshot_columns(&self, data: &HashMap<String, u64>) -> Result<Vec<(String, u64)>, String> {
        let mapped = Self::map_to_columns(data);
        if mapped.is_empty() {
            return Ok(Vec::new());
        }
        self.ensure_columns(&mapped.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>());
        let known = self.known_columns.borrow();
        for (column, value) in &mapped {
            if !known.contains(column) {
                return Err(format!("SQLite data column {column} could not be created"));
            }
            validate_import_count(*value)?;
        }
        let values: HashMap<_, _> = mapped.into_iter().collect();
        Ok(self
            .data_columns()
            .into_iter()
            .map(|column| {
                let value = values.get(&column).copied().unwrap_or(0);
                (column, value)
            })
            .collect())
    }

    fn write_day_stats(
        &self,
        conn: &Connection,
        date: &str,
        columns: &[(String, u64)],
    ) -> Result<(), String> {
        if columns.is_empty() {
            conn.execute(
                &format!("DELETE FROM {} WHERE date = ?1", self.table_name),
                [date],
            )
            .map_err(|e| format!("delete empty day: {e}"))?;
            return Ok(());
        }
        let names = columns
            .iter()
            .map(|(c, _)| c.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let placeholders = (0..columns.len())
            .map(|i| format!("?{}", i + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let assignments = columns
            .iter()
            .map(|(c, _)| format!("{c} = excluded.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        // A row-value comparison stays shallow even with >1000 dynamic key
        // columns; a long OR chain would exceed SQLite's expression depth.
        let stored = columns
            .iter()
            .map(|(c, _)| format!("{}.{c}", self.table_name))
            .collect::<Vec<_>>()
            .join(", ");
        let incoming = columns
            .iter()
            .map(|(c, _)| format!("excluded.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "INSERT INTO {} (date, {names}) VALUES (?1, {placeholders}) \
             ON CONFLICT(date) DO UPDATE SET {assignments} \
             WHERE ({stored}) IS NOT ({incoming})",
            self.table_name
        );
        let mut values = Vec::with_capacity(columns.len() + 1);
        values.push(rusqlite::types::Value::Text(date.to_string()));
        values.extend(
            columns
                .iter()
                .map(|(_, value)| rusqlite::types::Value::Integer(*value as i64)),
        );
        conn.prepare_cached(&sql)
            .map_err(|e| format!("prepare day snapshot: {e}"))?
            .execute(rusqlite::params_from_iter(values.iter()))
            .map_err(|e| format!("write day snapshot: {e}"))?;
        Ok(())
    }

    fn write_daily_summary(
        &self,
        conn: &Connection,
        date: &str,
        peaks: (u64, u64),
    ) -> Result<(), String> {
        let peak_kps = i64::try_from(peaks.0).unwrap_or(i64::MAX);
        let peak_cps = i64::try_from(peaks.1).unwrap_or(i64::MAX);
        let table = self.summary_table();
        let sql = format!(
            "INSERT INTO {table} (date, peak_kps, peak_cps) VALUES (?1, ?2, ?3) \
             ON CONFLICT(date) DO UPDATE SET \
             peak_kps = MAX(peak_kps, excluded.peak_kps), \
             peak_cps = MAX(peak_cps, excluded.peak_cps) \
             WHERE excluded.peak_kps > peak_kps OR excluded.peak_cps > peak_cps"
        );
        conn.prepare_cached(&sql)
            .map_err(|e| format!("prepare daily summary: {e}"))?
            .execute(rusqlite::params![date, peak_kps, peak_cps])
            .map_err(|e| format!("write daily summary: {e}"))?;
        Ok(())
    }

    /// Replace a day's peak summary exactly (no MAX), so a snapshot or sync
    /// that carries a lowered peak (for example after an Overwrite import)
    /// is not raised back to a stale stored peak.
    fn write_daily_summary_replace(
        &self,
        conn: &Connection,
        date: &str,
        peaks: (u64, u64),
    ) -> Result<(), String> {
        let peak_kps =
            i64::try_from(peaks.0).map_err(|_| "daily peak exceeds supported range".to_string())?;
        let peak_cps =
            i64::try_from(peaks.1).map_err(|_| "daily peak exceeds supported range".to_string())?;
        let table = self.summary_table();
        let sql = format!(
            "INSERT INTO {table} (date, peak_kps, peak_cps) VALUES (?1, ?2, ?3) \
             ON CONFLICT(date) DO UPDATE SET \
             peak_kps = excluded.peak_kps, peak_cps = excluded.peak_cps \
             WHERE peak_kps IS NOT excluded.peak_kps OR peak_cps IS NOT excluded.peak_cps"
        );
        conn.prepare_cached(&sql)
            .map_err(|e| format!("prepare replace daily summary: {e}"))?
            .execute(rusqlite::params![date, peak_kps, peak_cps])
            .map_err(|e| format!("replace daily summary: {e}"))?;
        Ok(())
    }

    fn write_daily_apps(
        &self,
        conn: &Connection,
        date: &str,
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        let table = self.app_stats_table();
        let existing = conn
            .prepare_cached(&format!("SELECT app FROM {table} WHERE date = ?1"))
            .map_err(|e| format!("prepare existing apps: {e}"))?
            .query_map([date], |row| row.get::<_, String>(0))
            .map_err(|e| format!("query existing apps: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("read existing apps: {e}"))?;
        let mut delete = conn
            .prepare_cached(&format!("DELETE FROM {table} WHERE date = ?1 AND app = ?2"))
            .map_err(|e| format!("prepare removed apps: {e}"))?;
        for app in existing.iter().filter(|app| !apps.contains_key(*app)) {
            delete
                .execute(rusqlite::params![date, app])
                .map_err(|e| format!("delete removed app: {e}"))?;
        }
        let sql = format!(
            "INSERT INTO {table} (date, app, keys, clicks) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(date, app) DO UPDATE SET keys = excluded.keys, clicks = excluded.clicks \
             WHERE {table}.keys IS NOT excluded.keys OR {table}.clicks IS NOT excluded.clicks"
        );
        let mut upsert = conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare app snapshot: {e}"))?;
        for (app, &(keys, clicks)) in apps {
            let keys = i64::try_from(keys).unwrap_or(i64::MAX);
            let clicks = i64::try_from(clicks).unwrap_or(i64::MAX);
            upsert
                .execute(rusqlite::params![date, app, keys, clicks])
                .map_err(|e| format!("write app snapshot: {e}"))?;
        }
        Ok(())
    }

    /// Read one day's wide row into a label map (only non-zero cells).
    fn read_wide_row(&self, date: &str) -> Result<HashMap<String, u64>, String> {
        let cache = self.column_cache();
        if cache.columns.is_empty() {
            return Ok(HashMap::new());
        }
        // SQL string is built only on schema change; `prepare_cached` still
        // dedups the prepared statement, but we skip rebuilding the SQL text.
        let sql = format!(
            "SELECT {} FROM {} WHERE date = ?1",
            cache.col_list, self.table_name
        );
        let labels = cache.labels.clone();
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare select row: {e}"))?;
        let rows = stmt
            .query_map([date], |row| {
                let mut out = HashMap::new();
                for (i, label) in labels.iter().enumerate() {
                    let v: Option<i64> = row.get(i)?;
                    if let (Some(v), Some(label)) = (v, label) {
                        if v > 0 {
                            out.insert(label.clone(), v as u64);
                        }
                    }
                }
                Ok(out)
            })
            .map_err(|e| format!("query row: {e}"))?;
        let mut map = HashMap::new();
        for r in rows {
            map.extend(r.map_err(|e| format!("row: {e}"))?);
        }
        Ok(map)
    }

    /// Name of the per-day peak-summary companion table.
    fn summary_table(&self) -> String {
        format!("{}_summary", self.table_name)
    }

    fn init_summary_table(&self) {
        let summary = self.summary_table();
        let exists: bool = {
            let mut stmt = self
                .conn
                .prepare_cached(
                    "SELECT COUNT(*) FROM sqlite_master \
                     WHERE type='table' AND name=?1",
                )
                .expect("Failed to prepare summary schema check");
            stmt.query_row([&summary], |row| row.get::<_, i64>(0))
                .unwrap_or(0)
                > 0
        };
        if exists {
            return;
        }
        let sql = format!(
            "CREATE TABLE IF NOT EXISTS {} (\
             date TEXT PRIMARY KEY, peak_kps INTEGER NOT NULL DEFAULT 0, \
             peak_cps INTEGER NOT NULL DEFAULT 0)",
            summary
        );
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create summary table");
        tinfo!("sqlite", "Created daily summary table '{}'.", summary);
    }

    /// Name of the per-day per-app companion table.
    fn app_stats_table(&self) -> String {
        format!("{}_app", self.table_name)
    }

    fn init_app_stats_table(&self) {
        let app_stats = self.app_stats_table();
        let exists: bool = {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1")
                .expect("Failed to prepare app-stats schema check");
            stmt.query_row([&app_stats], |row| row.get::<_, i64>(0))
                .unwrap_or(0)
                > 0
        };
        if exists {
            return;
        }
        let sql = format!(
            "CREATE TABLE IF NOT EXISTS {} (date TEXT, app TEXT, keys INTEGER NOT NULL DEFAULT 0, clicks INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (date, app))",
            app_stats
        );
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create app-stats table");
        tinfo!("sqlite", "Created daily app-stats table '{}'.", app_stats);
    }

    /// Name of the table recording which days were completely mirrored from
    /// a primary. Its marker is written last so a partial mirror is untrusted.
    fn mirror_table(&self) -> String {
        format!("{}_mirror", self.table_name)
    }

    fn init_mirror_table(&self) {
        let mirror = self.mirror_table();
        let sql = format!("CREATE TABLE IF NOT EXISTS {mirror} (date TEXT PRIMARY KEY)");
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create mirror marker table");
    }
}

impl DatabaseBackend for SqliteBackend {
    fn backend_type(&self) -> BackendType {
        BackendType::Sqlite
    }

    fn identity(&self) -> String {
        format!("sqlite:{}:{}", self.path, self.table_name)
    }

    fn try_ping(&self) -> Result<(), String> {
        self.conn
            .execute_batch("SELECT 1")
            .map_err(|e| format!("sqlite ping: {e}"))
    }

    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        self.read_wide_row(date_str)
    }

    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let cache = self.column_cache();
        if cache.columns.is_empty() {
            return Ok(HashMap::new());
        }
        let sql = format!(
            "SELECT {} FROM {} WHERE date BETWEEN ?1 AND ?2",
            cache.sum_list, self.table_name
        );
        let labels = cache.labels.clone();
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare agg: {e}"))?;
        stmt.query_row([start_date, end_date], |row| {
            let mut map = HashMap::new();
            for (i, label) in labels.iter().enumerate() {
                let v: Option<i64> = row.get(i)?;
                if let (Some(v), Some(label)) = (v, label) {
                    if v > 0 {
                        map.insert(label.clone(), v as u64);
                    }
                }
            }
            Ok(map)
        })
        .map_err(|e| format!("query agg: {e}"))
    }

    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        // One query for the whole range instead of one per live day.
        let cache = self.column_cache();
        if cache.columns.is_empty() {
            return Ok(HashMap::new());
        }
        let sql = format!(
            "SELECT date, {} FROM {} WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
            cache.col_list, self.table_name
        );
        let labels = cache.labels.clone();
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare stats by day: {e}"))?;
        let rows = stmt
            .query_map([start_date, end_date], |row| {
                let date: String = row.get(0)?;
                let mut map = HashMap::new();
                for (i, label) in labels.iter().enumerate() {
                    if let (Some(v), Some(label)) = (row.get::<_, Option<i64>>(i + 1)?, label) {
                        if v > 0 {
                            map.insert(label.clone(), v as u64);
                        }
                    }
                }
                Ok((date, map))
            })
            .map_err(|e| format!("query stats by day: {e}"))?;
        let mut out = HashMap::new();
        for r in rows {
            let (date, map) = r.map_err(|e| format!("row stats by day: {e}"))?;
            out.insert(date, map);
        }
        Ok(out)
    }

    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let app_table = self.app_stats_table();
        let sql = format!(
            "SELECT date, app, keys, clicks FROM {} WHERE date BETWEEN ?1 AND ?2",
            app_table
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare app by day: {e}"))?;
        let rows = stmt
            .query_map([start_date, end_date], |row| {
                let date: String = row.get(0)?;
                let app: String = row.get(1)?;
                let keys: i64 = row.get(2)?;
                let clicks: i64 = row.get(3)?;
                Ok((date, app, keys.max(0) as u64, clicks.max(0) as u64))
            })
            .map_err(|e| format!("query app by day: {e}"))?;
        let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
        for r in rows {
            let (date, app, keys, clicks) = r.map_err(|e| format!("row app by day: {e}"))?;
            out.entry(date).or_default().insert(app, (keys, clicks));
        }
        Ok(out)
    }

    fn get_daily_totals(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        let cache = self.column_cache();
        let num_cols = cache.columns.len();
        let sql = if num_cols == 0 {
            format!(
                "SELECT date FROM {} WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
                self.table_name
            )
        } else {
            format!(
                "SELECT date, {} FROM {} WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
                cache.col_list, self.table_name
            )
        };
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare daily totals: {e}"))?;
        let rows = stmt
            .query_map([start_date, end_date], |row| {
                let date: String = row.get(0)?;
                let mut total: i64 = 0;
                for i in 0..num_cols {
                    if let Some(v) = row.get::<_, Option<i64>>(i + 1)? {
                        if v > 0 {
                            total += v;
                        }
                    }
                }
                Ok((date, total.max(0) as u64))
            })
            .map_err(|e| format!("query daily totals: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("row: {e}"))?);
        }
        Ok(out)
    }

    fn upsert_day_stats(&self, date_str: &str, data: &HashMap<String, u64>) -> Result<(), String> {
        let t0 = Instant::now();
        let key_count = data.len();
        let columns = self.snapshot_columns(data)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin tx: {e}"))?;
        self.write_day_stats(&tx, date_str, &columns)?;
        tx.commit().map_err(|e| format!("commit: {e}"))?;
        tdebug!(
            "sqlite",
            "upsert_day_stats({}): tx={:?} ({} keys)",
            date_str,
            t0.elapsed(),
            key_count,
        );
        Ok(())
    }

    fn upsert_day_snapshot(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        // Schema additions stay outside the transaction, as with imports.
        let columns = self.snapshot_columns(data)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin day snapshot: {e}"))?;
        self.write_day_stats(&tx, date_str, &columns)?;
        self.write_daily_summary_replace(&tx, date_str, peaks)?;
        self.write_daily_apps(&tx, date_str, apps)?;
        tx.commit().map_err(|e| format!("commit day snapshot: {e}"))
    }

    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        let t0 = Instant::now();
        let key_count = data.len();

        if data.is_empty() {
            tdebug!(
                "sqlite",
                "merge_incremental_stats({}): empty, nothing to do",
                date_str
            );
            return Ok(());
        }

        let col_vals = Self::map_to_columns(data);
        if col_vals.is_empty() {
            return Ok(());
        }
        self.ensure_columns(&col_vals.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>());

        // Additive merge: columns not mentioned keep their previous value.
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin tx: {e}"))?;
        let cols: Vec<String> = col_vals.iter().map(|(c, _)| c.clone()).collect();
        let col_list = cols.join(", ");
        let placeholders: Vec<String> =
            (0..col_vals.len()).map(|i| format!("?{}", i + 2)).collect();
        let set_clause: Vec<String> = cols
            .iter()
            .map(|c| format!("{} = {} + excluded.{}", c, c, c))
            .collect();
        let upsert_sql = format!(
            "INSERT INTO {} (date, {}) VALUES (?1, {}) \
             ON CONFLICT(date) DO UPDATE SET {}",
            self.table_name,
            col_list,
            placeholders.join(", "),
            set_clause.join(", ")
        );
        {
            let mut stmt = tx
                .prepare_cached(&upsert_sql)
                .map_err(|e| format!("prepare inc upsert: {e}"))?;
            let mut values: Vec<rusqlite::types::Value> = Vec::with_capacity(col_vals.len() + 1);
            values.push(rusqlite::types::Value::Text(date_str.to_string()));
            for (_, count) in &col_vals {
                values.push(rusqlite::types::Value::Integer(*count as i64));
            }
            stmt.execute(rusqlite::params_from_iter(values.iter()))
                .map_err(|e| format!("merge inc stat: {e}"))?;
        }
        tx.commit().map_err(|e| format!("commit: {e}"))?;
        tdebug!(
            "sqlite",
            "merge_incremental_stats({}): tx={:?} ({} keys)",
            date_str,
            t0.elapsed(),
            key_count,
        );
        Ok(())
    }

    fn upsert_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.write_daily_summary(&self.conn, date_str, (peak_kps, peak_cps))
    }

    fn replace_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.write_daily_summary_replace(&self.conn, date_str, (peak_kps, peak_cps))
    }

    fn get_daily_summary(&self, date_str: &str) -> Result<Option<(u64, u64)>, String> {
        let summary = self.summary_table();
        let sql = format!("SELECT peak_kps, peak_cps FROM {} WHERE date = ?1", summary);
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare summary select: {e}"))?;
        let result = stmt.query_row([date_str], |row| {
            let kps: i64 = row.get(0)?;
            let cps: i64 = row.get(1)?;
            Ok((kps.max(0) as u64, cps.max(0) as u64))
        });
        match result {
            Ok(pair) => Ok(Some(pair)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(format!("query daily summary: {e}")),
        }
    }

    fn get_daily_summary_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        let summary = self.summary_table();
        let sql = format!(
            "SELECT date, peak_kps, peak_cps FROM {} \
             WHERE date >= ?1 AND date <= ?2 ORDER BY date ASC",
            summary
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare summary range: {e}"))?;
        let rows = stmt
            .query_map([start_date, end_date], |row| {
                let date: String = row.get(0)?;
                let kps: i64 = row.get(1)?;
                let cps: i64 = row.get(2)?;
                Ok((date, kps.max(0) as u64, cps.max(0) as u64))
            })
            .map_err(|e| format!("query summary range: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("read summary range: {e}"))?);
        }
        Ok(out)
    }

    fn upsert_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin app tx: {e}"))?;
        self.write_daily_apps(&tx, date_str, app_stats)?;
        tx.commit().map_err(|e| format!("commit app: {e}"))?;
        Ok(())
    }

    fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let app_table = self.app_stats_table();
        let sql = format!(
            "SELECT app, SUM(keys), SUM(clicks) FROM {} \
             WHERE date BETWEEN ?1 AND ?2 GROUP BY app",
            app_table
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare app range: {e}"))?;
        let rows = stmt
            .query_map([start_date, end_date], |row| {
                let app: String = row.get(0)?;
                let keys: i64 = row.get(1)?;
                let clicks: i64 = row.get(2)?;
                Ok((app, keys.max(0) as u64, clicks.max(0) as u64))
            })
            .map_err(|e| format!("query app range: {e}"))?;
        let mut out = HashMap::new();
        for r in rows {
            let (app, keys, clicks) = r.map_err(|e| format!("read app range: {e}"))?;
            out.insert(app, (keys, clicks));
        }
        Ok(out)
    }

    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        fn param(s: &str) -> Box<dyn rusqlite::types::ToSql> {
            Box::new(s.to_string())
        }
        let t = &self.table_name;
        let slots = self.data_columns();
        let select_cols: Vec<String> = std::iter::once("date".to_string())
            .chain(slots.iter().cloned())
            .collect();
        let (sql, count_sql, params): (String, String, Vec<Box<dyn rusqlite::types::ToSql>>) =
            match (start_date, end_date) {
                (Some(s), Some(e)) => (
                    format!(
                        "SELECT {} FROM {} WHERE date >= ?1 AND date <= ?2 ORDER BY date",
                        select_cols.join(", "),
                        t
                    ),
                    format!("SELECT COUNT(*) FROM {} WHERE date >= ?1 AND date <= ?2", t),
                    vec![param(s), param(e)],
                ),
                (Some(s), None) => (
                    format!(
                        "SELECT {} FROM {} WHERE date >= ?1 ORDER BY date",
                        select_cols.join(", "),
                        t
                    ),
                    format!("SELECT COUNT(*) FROM {} WHERE date >= ?1", t),
                    vec![param(s)],
                ),
                (None, Some(e)) => (
                    format!(
                        "SELECT {} FROM {} WHERE date <= ?1 ORDER BY date",
                        select_cols.join(", "),
                        t
                    ),
                    format!("SELECT COUNT(*) FROM {} WHERE date <= ?1", t),
                    vec![param(e)],
                ),
                (None, None) => (
                    format!("SELECT {} FROM {} ORDER BY date", select_cols.join(", "), t),
                    format!("SELECT COUNT(*) FROM {}", t),
                    vec![],
                ),
            };

        let params_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(|p| p.as_ref()).collect();

        let total: u64 = {
            let mut stmt = self
                .conn
                .prepare_cached(&count_sql)
                .map_err(|e| format!("prepare count: {e}"))?;
            let count: i64 = stmt
                .query_row(params_refs.as_slice(), |row| row.get::<_, i64>(0))
                .map_err(|e| format!("count: {e}"))?;
            count.max(0) as u64
        };
        progress.set_total(total);

        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare export: {e}"))?;
        let mut rows = stmt
            .query(params_refs.as_slice())
            .map_err(|e| format!("query export: {e}"))?;

        let exported_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut out = String::with_capacity((total as usize).saturating_mul(80));

        out.push('{');
        write_json_str(&mut out, "backend");
        out.push_str(":\"sqlite\",");
        write_json_str(&mut out, "exported_at");
        out.push(':');
        write_json_str(&mut out, &exported_at);
        out.push_str(",\"records\":");

        let processed = match format {
            "flat" => {
                out.push('[');
                let mut first = true;
                let mut current = 0u64;
                let mut last_pct = -1i32;
                while let Some(row) = rows.next().map_err(|e| format!("row: {e}"))? {
                    current += 1;
                    let _pct = update_export_progress(progress, current, total, &mut last_pct);
                    let date: String = row.get(0).map_err(|e| format!("get date: {e}"))?;
                    let mut pairs: Vec<(String, i64)> = Vec::with_capacity(slots.len());
                    for (i, col) in slots.iter().enumerate() {
                        let v: Option<i64> = row.get(i + 1).map_err(|e| format!("get col: {e}"))?;
                        if let Some(v) = v {
                            if v > 0 {
                                pairs.push((col.clone(), v));
                            }
                        }
                    }
                    for (col, v) in pairs {
                        if v <= 0 {
                            continue;
                        }
                        let Some(label) = column_to_label(&col) else {
                            continue;
                        };
                        if first {
                            first = false;
                        } else {
                            out.push(',');
                        }
                        out.push_str("{\"date\":");
                        write_json_str(&mut out, &date);
                        out.push_str(",\"key\":");
                        write_json_str(&mut out, &label);
                        out.push_str(",\"count\":");
                        out.push_str(&v.to_string());
                        out.push('}');
                    }
                }
                out.push(']');
                current
            }
            _ => {
                out.push('{');
                let mut first_date = true;
                let mut current_date = String::new();
                let mut first_key = true;
                let mut current = 0u64;
                let mut last_pct = -1i32;
                while let Some(row) = rows.next().map_err(|e| format!("row: {e}"))? {
                    current += 1;
                    let _pct = update_export_progress(progress, current, total, &mut last_pct);
                    let date: String = row.get(0).map_err(|e| format!("get date: {e}"))?;
                    let mut pairs: Vec<(String, i64)> = Vec::with_capacity(slots.len());
                    for (i, col) in slots.iter().enumerate() {
                        let v: Option<i64> = row.get(i + 1).map_err(|e| format!("get col: {e}"))?;
                        if let Some(v) = v {
                            if v > 0 {
                                pairs.push((col.clone(), v));
                            }
                        }
                    }
                    if date != current_date {
                        if !first_date {
                            out.push('}');
                            out.push(',');
                        }
                        first_date = false;
                        current_date = date.clone();
                        first_key = true;
                        write_json_str(&mut out, &current_date);
                        out.push_str(":{");
                    }
                    for (col, v) in pairs {
                        if v <= 0 {
                            continue;
                        }
                        let Some(label) = column_to_label(&col) else {
                            continue;
                        };
                        if first_key {
                            first_key = false;
                        } else {
                            out.push(',');
                        }
                        write_json_str(&mut out, &label);
                        out.push(':');
                        out.push_str(&v.to_string());
                    }
                }
                if !first_date {
                    out.push('}');
                }
                out.push('}');
                current
            }
        };
        tdebug!(
            "sqlite",
            "export cursor exhausted: processed={}, expected={}",
            processed,
            total
        );
        out.push('}');
        Ok(out)
    }

    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
        let value: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("parse json: {e}"))?;

        let records_value = &value["records"];
        let records_map: HashMap<String, HashMap<String, u64>> = match records_value {
            serde_json::Value::Object(ref obj) => {
                let mut map = HashMap::new();
                for (date, data_value) in obj {
                    let data: HashMap<String, u64> = serde_json::from_value(data_value.clone())
                        .map_err(|e| format!("Invalid counts for '{}': {}", date, e))?;
                    if data
                        .values()
                        .any(|count| validate_import_count(*count).is_err())
                    {
                        return Err(format!(
                            "Invalid counts for '{}': values must not exceed {}",
                            date,
                            i64::MAX
                        )
                        .into());
                    }
                    map.insert(date.clone(), data);
                }
                if map.is_empty() {
                    twarn!("sqlite", "Import JSON contains 0 records, skipping.");
                    return Ok(());
                }
                map
            }
            serde_json::Value::Array(ref arr) => {
                let mut map: HashMap<String, HashMap<String, u64>> = HashMap::new();
                for item in arr {
                    let date = item["date"].as_str().map(String::from);
                    let key = item["key"].as_str().map(String::from);
                    let raw_count = item["count"].as_u64().ok_or_else(|| {
                        format!(
                            "Invalid count for '{:?}': expected a non-negative integer",
                            key
                        )
                    })?;
                    let count = validate_import_count(raw_count)?;
                    if let (Some(date), Some(key)) = (date, key) {
                        map.entry(date).or_default().insert(key, count);
                    }
                }
                if map.is_empty() {
                    twarn!("sqlite", "Import JSON contains 0 records, skipping.");
                    return Ok(());
                }
                map
            }
            _ => {
                return Err(
                    "Import JSON 'records' must be an object (nested) or array (flat)"
                        .to_string()
                        .into(),
                );
            }
        };

        for date in records_map.keys() {
            validate_import_date(date)?;
        }

        let total = records_map.len();
        let dates: Vec<&str> = records_map.keys().map(|s| s.as_str()).collect();

        // For Merge mode, read the existing wide rows first so we can add to them.
        let existing_map: HashMap<String, HashMap<String, u64>> = if mode == ImportMode::Merge {
            if dates.is_empty() {
                HashMap::new()
            } else {
                let mut map = HashMap::new();
                for date in &dates {
                    let row = self.read_wide_row(date)?;
                    map.insert((*date).to_string(), row);
                }
                map
            }
        } else {
            HashMap::new()
        };

        // Resolve every column we will ever need, then add the columns once
        // (outside the transaction, since ALTER TABLE inside a tx is fragile).
        let mut needed: Vec<String> = Vec::new();
        for (_, incoming) in &records_map {
            for label in incoming.keys() {
                if let Some(col) = label_to_column(label) {
                    needed.push(col.into_owned());
                }
            }
        }
        if mode == ImportMode::Merge {
            for (_, existing) in &existing_map {
                for label in existing.keys() {
                    if let Some(col) = label_to_column(label) {
                        needed.push(col.into_owned());
                    }
                }
            }
        }
        self.ensure_columns(&needed);

        let delete_sql = format!("DELETE FROM {} WHERE date = ?1", self.table_name);
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("begin tx: {e}"))?;

        {
            let mut del_stmt = tx
                .prepare_cached(&delete_sql)
                .map_err(|e| format!("prepare delete: {e}"))?;
            for (date, incoming) in &records_map {
                del_stmt
                    .execute([date.as_str()])
                    .map_err(|e| format!("delete: {e}"))?;

                let data = if mode == ImportMode::Merge {
                    let mut merged = existing_map.get(date).cloned().unwrap_or_default();
                    checked_merge_counts(&mut merged, incoming, date)?;
                    merged
                } else {
                    incoming.clone()
                };

                let col_vals = Self::map_to_columns(&data);
                if col_vals.is_empty() {
                    continue;
                }
                let cols: Vec<String> = col_vals.iter().map(|(c, _)| c.clone()).collect();
                let col_list = cols.join(", ");
                let placeholders: Vec<String> =
                    (0..col_vals.len()).map(|i| format!("?{}", i + 2)).collect();
                let insert_sql = format!(
                    "INSERT INTO {} (date, {}) VALUES (?1, {})",
                    self.table_name,
                    col_list,
                    placeholders.join(", ")
                );
                let mut ins_stmt = tx
                    .prepare_cached(&insert_sql)
                    .map_err(|e| format!("prepare insert: {e}"))?;
                let mut params: Vec<Box<dyn rusqlite::types::ToSql>> =
                    Vec::with_capacity(col_vals.len() + 1);
                params.push(Box::new(date.to_string()));
                for (_, count) in &col_vals {
                    params.push(Box::new(*count as i64));
                }
                let params_refs: Vec<&dyn rusqlite::types::ToSql> =
                    params.iter().map(|p| p.as_ref()).collect();
                ins_stmt
                    .execute(params_refs.as_slice())
                    .map_err(|e| format!("insert: {e}"))?;
            }
        }

        tx.commit().map_err(|e| format!("commit: {e}"))?;

        tinfo!(
            "sqlite",
            "Imported {} date records from JSON (mode: {:?}).",
            total,
            mode
        );
        Ok(())
    }

    fn get_dates(&self) -> Result<Vec<String>, String> {
        let sql = format!("SELECT DISTINCT date FROM {} ORDER BY date", self.table_name);
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare dates: {e}"))?;
        let dates = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("query dates: {e}"))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(dates)
    }

    fn clear_day(&self, date_str: &str) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("clear day transaction: {e}"))?;
        for table in [
            self.table_name.clone(),
            self.summary_table(),
            self.app_stats_table(),
            self.mirror_table(),
        ] {
            let exists: bool = {
                let mut stmt = tx
                    .prepare_cached(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    )
                    .map_err(|e| format!("clear day schema check: {e}"))?;
                stmt.query_row([&table], |r| r.get::<_, i64>(0))
                    .unwrap_or(0)
                    > 0
            };
            if exists {
                let sql = format!("DELETE FROM {} WHERE date = ?1", table);
                tx.execute(&sql, [date_str])
                    .map_err(|e| format!("clear day {}: {e}", table))?;
            }
        }
        tx.commit()
            .map_err(|e| format!("clear day commit: {e}"))
    }

    fn clear_all(&self) -> Result<(), String> {
        // Clear the main table AND its companions in one transaction. Leaving
        // stale summary/app rows behind would make fallback-to-primary failover
        // report fresh counts with old peaks and app attribution.
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("clear fallback transaction: {e}"))?;
        let mut tables = Vec::new();
        for table in [
            self.table_name.clone(),
            self.summary_table(),
            self.app_stats_table(),
            self.mirror_table(),
        ] {
            let exists: bool = {
                let mut stmt = tx
                    .prepare_cached(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    )
                    .map_err(|e| format!("clear fallback schema check: {e}"))?;
                stmt.query_row([&table], |r| r.get::<_, i64>(0))
                    .unwrap_or(0)
                    > 0
            };
            if exists {
                tables.push(table);
            }
        }
        for table in tables {
            let sql = format!("DELETE FROM {}", table);
            tx.execute(&sql, [])
                .map_err(|e| format!("clear fallback {}: {e}", table))?;
        }
        tx.commit()
            .map_err(|e| format!("clear fallback commit: {e}"))
    }

    fn mark_day_mirrored(&self, date_str: &str) -> Result<(), String> {
        let table = self.mirror_table();
        let sql = format!("INSERT INTO {table} (date) VALUES (?1) ON CONFLICT(date) DO NOTHING");
        self.conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare mirror marker: {e}"))?
            .execute(rusqlite::params![date_str])
            .map_err(|e| format!("mark day mirrored: {e}"))?;
        Ok(())
    }

    fn is_day_mirrored(&self, date_str: &str) -> Result<bool, String> {
        let table = self.mirror_table();
        let sql = format!("SELECT 1 FROM {table} WHERE date = ?1");
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| format!("prepare mirror marker select: {e}"))?;
        match stmt.query_row([date_str], |_| Ok(())) {
            Ok(()) => Ok(true),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(format!("query mirror marker: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk_common::config::SqliteConfig;

    fn test_cfg(path: &str) -> SqliteConfig {
        SqliteConfig {
            path: path.to_string(),
            table: "daily_stats".to_string(),
            backup: None,
        }
    }

    #[test]
    fn day_snapshot_skips_unchanged_rows_and_replaces_lowered_peaks() {
        let backend = SqliteBackend::new(&test_cfg(":memory:"));
        let date = "2026-12-14";
        let counts = HashMap::from([("a".into(), 10)]);
        let mut apps = HashMap::from([
            ("editor.exe".into(), (8, 0)),
            ("browser.exe".into(), (2, 1)),
        ]);
        backend
            .upsert_day_snapshot(date, &counts, (3, 2), &apps)
            .unwrap();
        let saved = backend.conn.total_changes();
        backend
            .upsert_day_snapshot(date, &counts, (3, 2), &apps)
            .unwrap();
        assert_eq!(
            backend.conn.total_changes(),
            saved,
            "an identical snapshot must perform no row writes"
        );
        backend
            .upsert_day_snapshot(date, &counts, (1, 0), &apps)
            .unwrap();
        assert_eq!(
            backend.conn.total_changes(),
            saved + 1,
            "a lowered peak replaces the stored summary row exactly once"
        );
        assert_eq!(backend.get_daily_summary(date).unwrap(), Some((1, 0)));
        let saved = backend.conn.total_changes();

        apps.insert("editor.exe".into(), (9, 0));
        backend
            .upsert_day_snapshot(date, &counts, (1, 0), &apps)
            .unwrap();
        assert_eq!(
            backend.conn.total_changes() - saved,
            1,
            "only the changed app row should be written"
        );
        assert_eq!(backend.get_daily_app_stats_range(date, date).unwrap(), apps);
    }

    #[test]
    fn day_snapshot_replaces_omitted_keys_and_removed_apps() {
        let backend = SqliteBackend::new(&test_cfg(":memory:"));
        let date = "2026-12-14";
        let original = HashMap::from([("a".into(), 10), ("b".into(), 8), ("unknown_42".into(), 5)]);
        let apps = HashMap::from([
            ("editor.exe".into(), (10, 0)),
            ("removed.exe".into(), (8, 0)),
        ]);
        backend
            .upsert_day_snapshot(date, &original, (3, 0), &apps)
            .unwrap();
        let replacement = HashMap::from([("a".into(), 4)]);
        let remaining = HashMap::from([("editor.exe".into(), (4, 0))]);
        backend
            .upsert_day_snapshot(date, &replacement, (3, 0), &remaining)
            .unwrap();
        assert_eq!(backend.get_stats_for_day(date).unwrap(), replacement);
        assert_eq!(
            backend.get_daily_app_stats_range(date, date).unwrap(),
            remaining
        );
        let saved = backend.conn.total_changes();
        backend
            .upsert_day_snapshot(date, &replacement, (3, 0), &remaining)
            .unwrap();
        assert_eq!(backend.conn.total_changes(), saved);

        backend
            .upsert_day_snapshot(date, &HashMap::new(), (3, 0), &HashMap::new())
            .unwrap();
        assert!(backend.get_stats_for_day(date).unwrap().is_empty());
        assert!(backend
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .is_empty());
        assert!(!backend.get_dates().unwrap().iter().any(|d| d == date));
    }

    #[test]
    fn day_snapshot_failure_rolls_back_all_tables_and_retry_is_absolute() {
        let backend = SqliteBackend::new(&test_cfg(":memory:"));
        let date = "2026-12-14";
        let original = HashMap::from([("a".into(), 2)]);
        let original_apps = HashMap::from([("old.exe".into(), (2, 0))]);
        backend
            .upsert_day_snapshot(date, &original, (2, 0), &original_apps)
            .unwrap();
        backend.conn.execute_batch(
            "CREATE TRIGGER reject_app_snapshot BEFORE INSERT ON daily_stats_app \
             WHEN NEW.app = 'fail.exe' BEGIN SELECT RAISE(ABORT, 'injected app save failure'); END;"
        ).unwrap();
        let updated = HashMap::from([("a".into(), 5)]);
        let updated_apps = HashMap::from([("fail.exe".into(), (5, 1))]);
        assert!(backend
            .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
            .is_err());
        assert_eq!(backend.get_stats_for_day(date).unwrap(), original);
        assert_eq!(backend.get_daily_summary(date).unwrap(), Some((2, 0)));
        assert_eq!(
            backend.get_daily_app_stats_range(date, date).unwrap(),
            original_apps
        );
        assert!(
            backend.conn.is_autocommit(),
            "the failed snapshot must release its transaction"
        );

        backend
            .conn
            .execute_batch("DROP TRIGGER reject_app_snapshot")
            .unwrap();
        backend
            .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
            .unwrap();
        assert_eq!(backend.get_stats_for_day(date).unwrap(), updated);
        assert_eq!(backend.get_daily_summary(date).unwrap(), Some((5, 1)));
        assert_eq!(
            backend.get_daily_app_stats_range(date, date).unwrap(),
            updated_apps
        );
        let saved = backend.conn.total_changes();
        backend
            .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
            .unwrap();
        assert_eq!(backend.conn.total_changes(), saved);
    }

    #[test]
    fn day_snapshot_works_with_existing_nullable_wide_schema() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-snapshot-wide-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("existing.sqlite");
        let b_column = label_to_column("b").unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, c41 INTEGER, {b_column} INTEGER DEFAULT 0); \
             INSERT INTO daily_stats VALUES ('2026-12-14', NULL, 7); \
             INSERT INTO daily_stats VALUES ('2026-12-13', 9, 1);"
        )).unwrap();
        drop(conn);
        let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        let date = "2026-12-14";
        let counts = HashMap::from([("a".into(), 3), ("unknown_42".into(), 2)]);
        backend
            .upsert_day_snapshot(date, &counts, (2, 0), &HashMap::new())
            .unwrap();
        assert_eq!(backend.get_stats_for_day(date).unwrap(), counts);
        assert_eq!(
            backend.get_stats_for_day("2026-12-13").unwrap(),
            HashMap::from([("a".into(), 9), ("b".into(), 1)])
        );
        let saved = backend.conn.total_changes();
        backend
            .upsert_day_snapshot(date, &counts, (2, 0), &HashMap::new())
            .unwrap();
        assert_eq!(backend.conn.total_changes(), saved);
        drop(backend);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn day_snapshot_supports_more_than_a_thousand_known_columns() {
        let backend = SqliteBackend::new(&test_cfg(":memory:"));
        let definitions = (111..1116)
            .map(|n| format!("c{n} INTEGER NOT NULL DEFAULT 0"))
            .collect::<Vec<_>>()
            .join(", ");
        backend.conn.execute_batch(&format!(
            "DROP TABLE daily_stats; CREATE TABLE daily_stats (date TEXT PRIMARY KEY, {definitions});"
        )).unwrap();
        backend.load_known_columns();
        let counts = HashMap::from([("unknown_0".into(), 3)]);
        backend
            .upsert_day_snapshot("2026-12-14", &counts, (0, 0), &HashMap::new())
            .unwrap();
        assert_eq!(backend.get_stats_for_day("2026-12-14").unwrap(), counts);
        let saved = backend.conn.total_changes();
        backend
            .upsert_day_snapshot("2026-12-14", &counts, (0, 0), &HashMap::new())
            .unwrap();
        assert_eq!(backend.conn.total_changes(), saved);
    }

    #[test]
    fn legacy_long_format_table_migrates_and_stays_writable() {
        let dir = std::env::temp_dir().join(format!(
            "km-legacy-migrate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, data TEXT NOT NULL); \
             INSERT INTO daily_stats VALUES ('2024-01-01', '{\"a\":10,\"enter\":5}'); \
             INSERT INTO daily_stats VALUES ('2024-01-02', '{\"a\":3}'); \
             INSERT INTO daily_stats VALUES ('2024-01-03', '{}');",
        )
        .unwrap();
        drop(conn);

        let mut backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        let day1 = backend.get_stats_for_day("2024-01-01").unwrap();
        assert_eq!(day1.get("a"), Some(&10));
        assert_eq!(day1.get("enter"), Some(&5));
        assert_eq!(
            backend.get_stats_for_day("2024-01-02").unwrap().get("a"),
            Some(&3)
        );
        assert!(backend
            .get_stats_for_day("2024-01-03")
            .unwrap()
            .is_empty());

        // The original table is kept as a backup with its legacy blobs intact.
        let conn = Connection::open(&path).unwrap();
        let backup_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM daily_stats_legacy_backup",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_rows, 3);
        let backup_blob: String = conn
            .query_row(
                "SELECT data FROM daily_stats_legacy_backup WHERE date='2024-01-01'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_blob, "{\"a\":10,\"enter\":5}");
        let main_cols: Vec<String> = conn
            .prepare("PRAGMA table_info(daily_stats)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert!(
            !main_cols.iter().any(|c| c.eq_ignore_ascii_case("data")),
            "migrated table must not retain the NOT NULL data column"
        );
        drop(conn);

        // Live saves and JSON imports both work on the migrated schema.
        backend
            .upsert_day_stats(
                "2024-01-01",
                &HashMap::from([("a".to_string(), 12u64)]),
            )
            .unwrap();
        assert_eq!(
            backend.get_stats_for_day("2024-01-01").unwrap().get("a"),
            Some(&12)
        );
        backend
            .import_from_json(
                r#"{"records":{"2024-02-01":{"a":2}}}"#,
                ImportMode::Overwrite,
            )
            .unwrap();
        assert_eq!(
            backend.get_stats_for_day("2024-02-01").unwrap().get("a"),
            Some(&2)
        );
        backend
            .import_from_json(
                r#"{"records":{"2024-02-01":{"a":3}}}"#,
                ImportMode::Merge,
            )
            .unwrap();
        assert_eq!(
            backend.get_stats_for_day("2024-02-01").unwrap().get("a"),
            Some(&5)
        );
        drop(backend);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_long_format_invalid_json_fails_and_keeps_original_table() {
        let dir = std::env::temp_dir().join(format!(
            "km-legacy-invalid-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, data TEXT NOT NULL); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'not-json');",
        )
        .unwrap();
        drop(conn);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        }));
        assert!(result.is_err(), "invalid legacy data must fail startup");
        let conn = Connection::open(&path).unwrap();
        let blob: String = conn
            .query_row(
                "SELECT data FROM daily_stats WHERE date='2024-01-01'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(blob, "not-json", "rolled-back migration must keep rows");
        let backup_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='daily_stats_legacy_backup'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_exists, 0);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_table_drop_column_failure_uses_transactional_rebuild() {
        let dir = std::env::temp_dir().join(format!(
            "km-legacy-drop-fail-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let a_col = label_to_column("a").unwrap().into_owned();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, {a_col} INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL); \
             CREATE INDEX idx_legacy_data ON daily_stats(data); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 7, '{{\"a\":10,\"enter\":5}}');"
        ))
        .unwrap();
        drop(conn);
        let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        let stats = backend.get_stats_for_day("2024-01-01").unwrap();
        assert_eq!(stats.get("a"), Some(&10));
        assert_eq!(stats.get("enter"), Some(&5));
        let conn = Connection::open(&path).unwrap();
        let backup_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM daily_stats_legacy_backup",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_rows, 1);
        drop(conn);
        drop(backend);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_flat_v2_table_migrates_and_stays_writable() {
        let dir = std::env::temp_dir().join(format!(
            "km-legacy-flat-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_stats (date TEXT, key TEXT, count INTEGER, \
             PRIMARY KEY (date, key)); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'enter', 5); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'cmd_r', 3); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'meta_r', 4); \
             INSERT INTO daily_stats VALUES ('2024-01-02', 'a', 2);",
        )
        .unwrap();
        drop(conn);

        let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        let day1 = backend.get_stats_for_day("2024-01-01").unwrap();
        assert_eq!(day1.get("a"), Some(&10));
        assert_eq!(day1.get("enter"), Some(&5));
        assert_eq!(
            day1.get("meta_r"),
            Some(&7),
            "cmd_r and meta_r must aggregate into one column"
        );
        assert!(!day1.contains_key("cmd_r"));
        assert_eq!(
            backend.get_stats_for_day("2024-01-02").unwrap().get("a"),
            Some(&2)
        );
        assert_eq!(
            backend.get_dates().unwrap(),
            vec!["2024-01-01".to_string(), "2024-01-02".to_string()]
        );

        // Wide-table snapshots with new columns must work after migration.
        let snapshot = HashMap::from([("a".to_string(), 12u64), ("b".to_string(), 1u64)]);
        backend
            .upsert_day_snapshot("2024-01-01", &snapshot, (4, 1), &HashMap::new())
            .unwrap();
        assert_eq!(backend.get_stats_for_day("2024-01-01").unwrap(), snapshot);
        drop(backend);

        // Original flat rows are preserved in the backup table and the main
        // table no longer has the flat schema.
        let conn = Connection::open(&path).unwrap();
        let backup_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM daily_stats_legacy_backup",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_rows, 5);
        let backup_cmd: i64 = conn
            .query_row(
                "SELECT \"count\" FROM daily_stats_legacy_backup \
                 WHERE date='2024-01-01' AND \"key\"='cmd_r'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_cmd, 3);
        let main_cols: Vec<String> = conn
            .prepare("PRAGMA table_info(daily_stats)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert!(main_cols.iter().any(|c| c.eq_ignore_ascii_case("date")));
        assert!(
            !main_cols.iter().any(|c| c.eq_ignore_ascii_case("key")),
            "migrated table must not keep the flat key column"
        );
        drop(conn);

        // Re-opening the migrated database is a no-op (idempotent migration).
        let reopened = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        assert_eq!(reopened.get_stats_for_day("2024-01-01").unwrap(), snapshot);
        assert_eq!(
            reopened.get_stats_for_day("2024-01-02").unwrap().get("a"),
            Some(&2)
        );
        drop(reopened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn assert_flat_legacy_migration_fails(
        case: &str,
        inserts: &str,
        expected_rows: &[(&str, &str, i64)],
        expected_error: &str,
    ) {
        let dir = std::env::temp_dir().join(format!(
            "km-legacy-flat-{}-{}-{}",
            case,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE daily_stats (date TEXT, key TEXT, count INTEGER, \
             PRIMARY KEY (date, key)); {inserts}"
        ))
        .unwrap();
        drop(conn);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
        }));
        let payload = result
            .err()
            .expect("invalid legacy flat table must fail startup");
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            message.contains(expected_error),
            "unexpected startup error: {message}"
        );

        let conn = Connection::open(&path).unwrap();
        let rows: Vec<(String, String, i64)> = conn
            .prepare("SELECT date, \"key\", \"count\" FROM daily_stats ORDER BY date, \"key\"")
            .unwrap()
            .query_map([], |row| -> rusqlite::Result<(String, String, i64)> {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let expected: Vec<(String, String, i64)> = expected_rows
            .iter()
            .map(|(date, key, count)| (date.to_string(), key.to_string(), *count))
            .collect();
        assert_eq!(rows, expected, "failed migration must keep original rows");
        let backup_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master \
                 WHERE type='table' AND name='daily_stats_legacy_backup'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(backup_exists, 0, "no backup table may be left behind");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_flat_invalid_count_fails_and_keeps_original_table() {
        assert_flat_legacy_migration_fails(
            "bad-count",
            "INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
             INSERT INTO daily_stats VALUES ('2024-01-02', 'a', -5);",
            &[("2024-01-01", "a", 10), ("2024-01-02", "a", -5)],
            "计数无效",
        );
    }

    #[test]
    fn legacy_flat_unmappable_label_fails_and_keeps_original_table() {
        assert_flat_legacy_migration_fails(
            "bad-label",
            "INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
             INSERT INTO daily_stats VALUES ('2024-01-01', 'bogus_key', 3);",
            &[("2024-01-01", "a", 10), ("2024-01-01", "bogus_key", 3)],
            "无法映射到宽表列",
        );
    }

    #[test]
    fn legacy_flat_aggregate_overflow_fails_and_keeps_original_table() {
        assert_flat_legacy_migration_fails(
            "overflow",
            "INSERT INTO daily_stats VALUES ('2024-01-02', 'cmd_r', 9223372036854775807); \
             INSERT INTO daily_stats VALUES ('2024-01-02', 'meta_r', 1);",
            &[
                ("2024-01-02", "cmd_r", i64::MAX),
                ("2024-01-02", "meta_r", 1),
            ],
            "聚合失败",
        );
    }

    #[test]
    fn import_rejects_counts_outside_supported_range() {
        let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
        let nested = format!(
            "{{\"records\":{{\"2024-01-01\":{{\"a\":{}}}}}}}",
            i64::MAX as u64 + 1
        );
        assert!(backend
            .import_from_json(&nested, ImportMode::Overwrite)
            .is_err());
        let flat = format!(
            "{{\"records\":[{{\"date\":\"2024-01-01\",\"key\":\"a\",\"count\":{}}}]}}",
            i64::MAX as u64 + 1
        );
        assert!(backend
            .import_from_json(&flat, ImportMode::Overwrite)
            .is_err());
        assert!(backend.get_stats_for_day("2024-01-01").unwrap().is_empty());
    }

    #[test]
    fn import_merge_rejects_overflow_without_committing() {
        let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
        backend
            .import_from_json(
                &format!(
                    "{{\"records\":{{\"2024-01-01\":{{\"a\":{}}}}}}}",
                    i64::MAX as u64 - 1
                ),
                ImportMode::Overwrite,
            )
            .unwrap();
        let err = backend
            .import_from_json(
                "{\"records\":{\"2024-01-01\":{\"a\":2}}}",
                ImportMode::Merge,
            )
            .unwrap_err();
        assert!(
            err.message.contains("overflow") || err.message.contains("maximum supported"),
            "{err}"
        );
        assert_eq!(
            backend.get_stats_for_day("2024-01-01").unwrap().get("a"),
            Some(&(i64::MAX as u64 - 1))
        );
    }

    #[test]
    fn merge_import_propagates_read_row_error() {
        let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
        let date = "2024-01-01";
        let a_col = label_to_column("a").unwrap().into_owned();
        let b_col = label_to_column("b").unwrap().into_owned();
        backend
            .upsert_day_stats(
                date,
                &HashMap::from([("a".to_string(), 10u64), ("b".to_string(), 4u64)]),
            )
            .unwrap();
        // Store TEXT in a data column so `read_wide_row` fails with a type error.
        backend
            .conn
            .execute_batch(&format!(
                "UPDATE daily_stats SET {a_col} = 'not-an-integer' WHERE date = '{date}'"
            ))
            .unwrap();

        let err = backend
            .import_from_json(
                &format!("{{\"records\":{{\"{date}\":{{\"b\":7}}}}}}"),
                ImportMode::Merge,
            )
            .unwrap_err();
        assert!(
            err.message.starts_with("row:"),
            "unexpected merge error: {err}"
        );

        // A failed Merge read must neither delete nor partially rewrite the row.
        let (a_raw, b_raw): (String, i64) = backend
            .conn
            .query_row(
                &format!("SELECT {a_col}, {b_col} FROM daily_stats WHERE date = ?1"),
                [date],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .unwrap();
        assert_eq!(a_raw, "not-an-integer");
        assert_eq!(b_raw, 4);
    }

    #[test]
    fn clear_all_removes_all_companion_tables() {
        let backend = SqliteBackend::new(&test_cfg(":memory:"));
        let mut data = HashMap::new();
        data.insert("a".to_string(), 10);
        backend.upsert_day_stats("2024-01-01", &data).unwrap();
        backend.upsert_daily_summary("2024-01-01", 3, 4).unwrap();
        let mut apps = HashMap::new();
        apps.insert("app.exe".to_string(), (5, 6));
        backend.upsert_daily_app_stats("2024-01-01", &apps).unwrap();
        backend.clear_all().unwrap();
        assert!(backend.get_stats_for_day("2024-01-01").unwrap().is_empty());
        assert_eq!(backend.get_daily_summary("2024-01-01").unwrap(), None);
        assert!(backend
            .get_daily_app_stats_range("2024-01-01", "2024-01-01")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn wide_roundtrip() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        let mut data = HashMap::new();
        data.insert("a".to_string(), 10);
        data.insert("enter".to_string(), 5);
        data.insert("unknown_42".to_string(), 3);
        data.insert("m_unknown_7".to_string(), 2);
        backend.upsert_day_stats("2024-01-01", &data).unwrap();
        let got = backend.get_stats_for_day("2024-01-01").unwrap();
        assert_eq!(got.get("a"), Some(&10));
        assert_eq!(got.get("enter"), Some(&5));
        assert_eq!(got.get("unknown_42"), Some(&3));
        assert_eq!(got.get("m_unknown_7"), Some(&2));
    }

    #[test]
    fn unknown_keys_get_distinct_columns() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        let mut d1 = HashMap::new();
        d1.insert("unknown_42".to_string(), 1);
        d1.insert("unknown_99".to_string(), 2);
        backend.upsert_day_stats("2024-01-01", &d1).unwrap();
        let got = backend.get_stats_for_day("2024-01-01").unwrap();
        // Each unknown key keeps its own value (not merged into one bucket).
        assert_eq!(got.get("unknown_42"), Some(&1));
        assert_eq!(got.get("unknown_99"), Some(&2));
    }

    #[test]
    fn range_aggregation() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        let mut d1 = HashMap::new();
        d1.insert("a".to_string(), 10);
        let mut d2 = HashMap::new();
        d2.insert("a".to_string(), 5);
        d2.insert("b".to_string(), 2);
        backend.upsert_day_stats("2024-01-01", &d1).unwrap();
        backend.upsert_day_stats("2024-01-02", &d2).unwrap();
        let range = backend
            .get_stats_for_range("2024-01-01", "2024-01-02")
            .unwrap();
        assert_eq!(range.get("a"), Some(&15));
        assert_eq!(range.get("b"), Some(&2));
    }

    #[test]
    fn daily_totals() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        let mut d1 = HashMap::new();
        d1.insert("a".to_string(), 10);
        d1.insert("b".to_string(), 5);
        backend.upsert_day_stats("2024-01-01", &d1).unwrap();
        let totals = backend
            .get_daily_totals("2024-01-01", "2024-01-01")
            .unwrap();
        assert_eq!(totals, vec![("2024-01-01".to_string(), 15)]);
    }

    #[test]
    fn merge_adds_to_existing() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        let mut d1 = HashMap::new();
        d1.insert("a".to_string(), 10);
        backend.upsert_day_stats("2024-01-01", &d1).unwrap();
        let mut inc = HashMap::new();
        inc.insert("a".to_string(), 5);
        inc.insert("b".to_string(), 3);
        backend.merge_incremental_stats("2024-01-01", &inc).unwrap();
        let got = backend.get_stats_for_day("2024-01-01").unwrap();
        assert_eq!(got.get("a"), Some(&15));
        assert_eq!(got.get("b"), Some(&3));
    }

    #[test]
    fn upsert_day_snapshot_lowers_peak() {
        let cfg = test_cfg(":memory:");
        let backend = SqliteBackend::new(&cfg);
        backend.upsert_daily_summary("2024-01-01", 500, 400).unwrap();
        // Incremental summary upserts stay monotonic.
        backend.upsert_daily_summary("2024-01-01", 100, 80).unwrap();
        assert_eq!(
            backend.get_daily_summary("2024-01-01").unwrap(),
            Some((500, 400))
        );
        // A full-day snapshot replaces the stored peak, matching Overwrite
        // import semantics so an old high peak cannot come back.
        backend
            .upsert_day_snapshot(
                "2024-01-01",
                &HashMap::from([("a".to_string(), 10u64)]),
                (100, 80),
                &HashMap::new(),
            )
            .unwrap();
        assert_eq!(
            backend.get_daily_summary("2024-01-01").unwrap(),
            Some((100, 80))
        );
    }
}
