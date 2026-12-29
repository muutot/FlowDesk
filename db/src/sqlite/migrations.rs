use super::*;

impl SqliteBackend {
pub(super)     fn migrate_legacy_schema(&self) -> Result<(), String> {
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
pub(super)     fn rebuild_legacy_table(&self, wide_columns: &[String]) -> Result<(), String> {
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
pub(super)     fn rebuild_legacy_flat_table(&self) -> Result<(), String> {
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
}
