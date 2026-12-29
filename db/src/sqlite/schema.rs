use super::*;

pub(super) fn validate_identifier(name: &str, label: &str) -> Result<(), String> {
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
pub(super) struct ColumnCache {
    pub(super) columns: Arc<Vec<String>>,
    /// `c1, c2, ...` fragment reused by every SELECT.
    pub(super) col_list: Arc<str>,
    /// `SUM(c1), SUM(c2), ...` fragment for range aggregation.
    pub(super) sum_list: Arc<str>,
    /// Column -> label resolved once, so reads avoid a global HashMap lookup
    /// per column per row.
    pub(super) labels: Arc<Vec<Option<String>>>,
}

impl SqliteBackend {
    /// Column names of the main stats table (in declared order).
pub(super)     fn table_columns(&self) -> Vec<String> {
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
pub(super)     fn rebuild_cache(&self) {
        let cols = self.data_cols.borrow();
        let mut cache = self.cache.borrow_mut();
        cache.columns = Arc::new(cols.clone());
        cache.col_list = Arc::from(cols.join(", "));
        let sums: Vec<String> = cols.iter().map(|c| format!("SUM({c})")).collect();
        cache.sum_list = Arc::from(sums.join(", "));
        cache.labels = Arc::new(cols.iter().map(|c| column_to_label(c)).collect::<Vec<_>>());
    }

    /// Cheap clone of the precomputed query metadata (one atomic per Arc).
pub(super)     fn column_cache(&self) -> ColumnCache {
        self.cache.borrow().clone()
    }

    /// Ordered list of physical data columns (`c{N}` / `m{N}`), in
    /// table-definition order. Used as the single source of truth for reading
    /// wide rows by index.
pub(super)     fn data_columns(&self) -> Vec<String> {
        self.data_cols.borrow().clone()
    }

pub(super)     fn create_wide_table(&self) {
        let sql = format!(
            "CREATE TABLE IF NOT EXISTS {} (date TEXT PRIMARY KEY)",
            self.table_name
        );
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create wide table");
    }

pub(super)     fn init_db(&self) {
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

    /// Populate `known_columns` from the physical table schema.
pub(super)     fn load_known_columns(&self) {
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
pub(super)     fn ensure_columns(&self, cols: &[String]) {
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
pub(super)     fn map_to_columns(data: &HashMap<String, u64>) -> Vec<(String, u64)> {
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
pub(super)     fn snapshot_columns(&self, data: &HashMap<String, u64>) -> Result<Vec<(String, u64)>, String> {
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

    /// Name of the per-day peak-summary companion table.
pub(super)     fn summary_table(&self) -> String {
        format!("{}_summary", self.table_name)
    }

pub(super)     fn init_summary_table(&self) {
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
pub(super)     fn app_stats_table(&self) -> String {
        format!("{}_app", self.table_name)
    }

pub(super)     fn init_app_stats_table(&self) {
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
pub(super)     fn mirror_table(&self) -> String {
        format!("{}_mirror", self.table_name)
    }

pub(super)     fn init_mirror_table(&self) {
        let mirror = self.mirror_table();
        let sql = format!("CREATE TABLE IF NOT EXISTS {mirror} (date TEXT PRIMARY KEY)");
        self.conn
            .execute_batch(&sql)
            .expect("Failed to create mirror marker table");
    }
}
