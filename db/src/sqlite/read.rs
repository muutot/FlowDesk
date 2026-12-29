use super::*;

impl SqliteBackend {
    /// Read one day's wide row into a label map (only non-zero cells).
pub(super)     fn read_wide_row(&self, date: &str) -> Result<HashMap<String, u64>, String> {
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
}
