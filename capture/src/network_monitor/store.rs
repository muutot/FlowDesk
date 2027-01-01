use super::*;
use std::io::Write;

/// SQLite store for daily aggregate rows (`network.sqlite`, WAL mode).
pub struct NetworkStore {
    pub(super) conn: Mutex<Connection>,
}

impl NetworkStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        let label = path.display().to_string();
        let conn = Connection::open(path)
            .map_err(|e| format!("无法打开网络流量数据库 {label}：{e}"))?;
        crate::storage::verify_writable(&conn, &label)?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS daily_traffic (
                 date TEXT PRIMARY KEY,
                 up_bytes INTEGER NOT NULL DEFAULT 0,
                 down_bytes INTEGER NOT NULL DEFAULT 0,
                 updated_at INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;",
        )
        .map_err(|e| format!("初始化网络流量数据库失败：{e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn upsert_days(&self, rows: &[DailyTraffic], updated_at: i64) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        upsert_days_tx(&tx, rows, updated_at)?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn day(&self, date: &str) -> Result<Option<DailyTraffic>, String> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT date, up_bytes, down_bytes FROM daily_traffic WHERE date=?1",
            [date],
            read_day,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn all_days(&self) -> Result<Vec<DailyTraffic>, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT date, up_bytes, down_bytes FROM daily_traffic ORDER BY date")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], read_day)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Merge import: add backup bytes into existing days.
    pub fn merge_import(&self, rows: &[DailyTraffic]) -> Result<(), String> {
        validate_backup_rows(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        merge_import_tx(&tx, rows, now_epoch_ms())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Idempotent restore scoped to the dates present in the backup; other
    /// dates are left untouched.
    pub fn replace_import(&self, rows: &[DailyTraffic]) -> Result<(), String> {
        validate_backup_rows(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        replace_import_tx(&tx, rows, now_epoch_ms())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Persist unflushed in-memory rows and apply a backup import in one
    /// transaction, returning today's resulting row. An overwrite replaces
    /// only the dates present in the backup, so pending bytes for other dates
    /// survive; a merge adds the backup on top of the pending totals.
    pub fn import_with_pending(
        &self,
        pending: &[DailyTraffic],
        rows: &[DailyTraffic],
        mode: crate::database::ImportMode,
        today: &str,
        updated_at: i64,
    ) -> Result<DailyTraffic, String> {
        validate_backup_rows(rows)?;
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        upsert_days_tx(&tx, pending, updated_at)?;
        match mode {
            crate::database::ImportMode::Merge => merge_import_tx(&tx, rows, updated_at)?,
            crate::database::ImportMode::Overwrite => replace_import_tx(&tx, rows, updated_at)?,
        }
        let today_row = tx
            .query_row(
                "SELECT date, up_bytes, down_bytes FROM daily_traffic WHERE date=?1",
                [today],
                read_day,
            )
            .optional()
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(today_row.unwrap_or(DailyTraffic {
            date: today.to_string(),
            up_bytes: 0,
            down_bytes: 0,
        }))
    }
}

fn read_day(row: &rusqlite::Row<'_>) -> rusqlite::Result<DailyTraffic> {
    Ok(DailyTraffic {
        date: row.get(0)?,
        up_bytes: row.get::<_, i64>(1)?.max(0) as u64,
        down_bytes: row.get::<_, i64>(2)?.max(0) as u64,
    })
}

fn upsert_days_tx(
    tx: &rusqlite::Transaction<'_>,
    rows: &[DailyTraffic],
    updated_at: i64,
) -> Result<(), String> {
    for row in rows {
        tx.execute(
            "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
             VALUES(?1,?2,?3,?4)
             ON CONFLICT(date) DO UPDATE SET
               up_bytes=excluded.up_bytes,
               down_bytes=excluded.down_bytes,
               updated_at=excluded.updated_at",
            params![
                row.date,
                row.up_bytes.min(i64::MAX as u64) as i64,
                row.down_bytes.min(i64::MAX as u64) as i64,
                updated_at
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn merge_import_tx(
    tx: &rusqlite::Transaction<'_>,
    rows: &[DailyTraffic],
    updated_at: i64,
) -> Result<(), String> {
    for row in rows {
        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT up_bytes, down_bytes FROM daily_traffic WHERE date=?1",
                [&row.date],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let (up, down) = existing.unwrap_or((0, 0));
        let up = (up.max(0) as u64)
            .saturating_add(row.up_bytes)
            .min(i64::MAX as u64) as i64;
        let down = (down.max(0) as u64)
            .saturating_add(row.down_bytes)
            .min(i64::MAX as u64) as i64;
        tx.execute(
            "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
             VALUES(?1,?2,?3,?4)
             ON CONFLICT(date) DO UPDATE SET
               up_bytes=excluded.up_bytes,
               down_bytes=excluded.down_bytes,
               updated_at=excluded.updated_at",
            params![row.date, up, down, updated_at],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn replace_import_tx(
    tx: &rusqlite::Transaction<'_>,
    rows: &[DailyTraffic],
    updated_at: i64,
) -> Result<(), String> {
    for row in rows {
        tx.execute("DELETE FROM daily_traffic WHERE date=?1", [&row.date])
            .map_err(|e| e.to_string())?;
        if row.up_bytes > 0 || row.down_bytes > 0 {
            tx.execute(
                "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
                 VALUES(?1,?2,?3,?4)",
                params![row.date, row.up_bytes as i64, row.down_bytes as i64, updated_at],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct NetworkSettings {
    #[serde(default)]
    pub(super) selection: NetworkSelection,
    #[serde(default)]
    pub(super) budget: NetworkBudgetSettings,
    #[serde(default)]
    pub(super) budget_alerts: BudgetAlertState,
}

pub(super) fn load_settings(path: &Path) -> NetworkSettings {
    if path.as_os_str().is_empty() {
        return NetworkSettings::default();
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return NetworkSettings::default();
    };
    let Ok(mut settings) = serde_json::from_str::<NetworkSettings>(&text) else {
        return NetworkSettings::default();
    };
    settings.selection =
        SelectionMode::parse(&settings.selection.mode, settings.selection.adapter.as_deref())
            .map(|mode| mode.to_selection())
            .unwrap_or_default();
    settings.budget = settings.budget.sanitized();
    settings.budget_alerts = settings.budget_alerts.sanitized();
    settings
}

#[cfg(test)]
pub(super) fn load_selection(path: &Path) -> SelectionMode {
    let settings = load_settings(path);
    SelectionMode::parse(&settings.selection.mode, settings.selection.adapter.as_deref())
        .unwrap_or(SelectionMode::Auto)
}

pub(super) fn save_settings(path: &Path, settings: &NetworkSettings) -> Result<(), String> {
    // Runtime test fixtures use an empty settings path; never write a
    // relative `.tmp` file into the working directory for them.
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建网络流量设置目录：{e}"))?;
        }
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("无法保存网络流量设置：{e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("无法保存网络流量设置：{e}"));
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn save_selection(path: &Path, selection: &NetworkSelection) -> Result<(), String> {
    let mut settings = load_settings(path);
    settings.selection = selection.clone();
    save_settings(path, &settings)
}
