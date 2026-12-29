use super::*;

impl SqliteBackend {
pub(super)     fn write_day_stats(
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

pub(super)     fn write_daily_summary(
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
pub(super)     fn write_daily_summary_replace(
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

pub(super)     fn write_daily_apps(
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
}
