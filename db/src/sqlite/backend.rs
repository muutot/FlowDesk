use super::*;
use crate::DayRow;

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

    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        if dates.is_empty() {
            return Ok(Vec::new());
        }
        let mut sorted = dates.to_vec();
        sorted.sort();
        let start = sorted.first().expect("non-empty dates").clone();
        let end = sorted.last().expect("non-empty dates").clone();
        // Four local range queries total instead of three per date, so the
        // startup backup-sync read stays fast even with years of history.
        let counts_by_day = self.get_stats_by_day(&start, &end)?;
        let peaks_by_day: HashMap<String, (u64, u64)> = self
            .get_daily_summary_range(&start, &end)?
            .into_iter()
            .map(|(date, kps, cps)| (date, (kps, cps)))
            .collect();
        let apps_by_day = self.get_daily_app_stats_by_day(&start, &end)?;
        Ok(sorted
            .into_iter()
            .map(|date| DayRow {
                counts: counts_by_day.get(&date).cloned().unwrap_or_default(),
                peaks: peaks_by_day.get(&date).copied().unwrap_or((0, 0)),
                apps: apps_by_day.get(&date).cloned().unwrap_or_default(),
                date,
            })
            .collect())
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
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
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
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }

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
                    if progress.is_cancelled() {
                        return Err(crate::EXPORT_CANCELLED.to_string());
                    }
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
                    if progress.is_cancelled() {
                        return Err(crate::EXPORT_CANCELLED.to_string());
                    }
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
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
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
