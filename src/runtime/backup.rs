use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct DayMetadata {
    pub(super) date: String,
    pub(super) peak_kps: u64,
    pub(super) peak_cps: u64,
    pub(super) apps: HashMap<String, (u64, u64)>,
}

impl Runtime {
    /// A failed save must not prevent recovery of the still-live counters.
    pub fn export(&self) -> Result<String, String> {
        let save_error = self.flush().err();
        self.snapshot_backup(save_error)
    }
    /// Read-only backup: never clears pending changes or writes to either DB.
    pub fn export_snapshot(&self) -> Result<String, String> {
        let save_error = self.last_save_error.lock().clone();
        self.snapshot_backup(save_error)
    }
pub(super)     fn snapshot_backup(&self, save_error: Option<String>) -> Result<String, String> {
        let _operation = self.operation.lock();
        self.snapshot_backup_unlocked(save_error)
    }
    /// Caller already holds the `operation` lock (archive restore points and
    /// complete archive export run under it). Read-only snapshot of the live
    /// counters, day database, activity (including gzip archives), foreground
    /// daily rows and network rows.
pub(super)     fn snapshot_backup_unlocked(&self, save_error: Option<String>) -> Result<String, String> {
        // Freeze the live part at one instant while excluding saves/imports.
        // Release the data lock before DB queries so capture is not blocked.
        let (days, pending, unflushed) = {
            let db = self.db.lock();
            db.reset_read_degraded();
            let snapshot = loop {
                self.ensure_day_bases_for_db(&db, true)?;
                let data = self.data.read();
                if data.needs_base() {
                    drop(data);
                    continue;
                }
                let snapshot = (
                    data.snapshot_days(),
                    data.activity.pending.clone(),
                    data.has_pending_changes(),
                );
                drop(data);
                break snapshot;
            };
            drop(db);
            snapshot
        };
        let db = self.db.lock();
        let mut legacy: Value =
            serde_json::from_str(&db.export_checked()?).map_err(|e| e.to_string())?;
        let records = legacy
            .get_mut("records")
            .and_then(Value::as_object_mut)
            .ok_or("备份数据库记录格式无效")?;
        // These are full-day totals, not deltas. Replace a partly saved day
        // rather than adding it again after a failed companion DB write.
        for day in &days {
            records.insert(day.date.clone(), json!(day.counts));
        }
        let mut dates: Vec<_> = records.keys().cloned().collect();
        dates.sort();
        let first = dates.first().cloned().unwrap_or_default();
        let last = dates.last().cloned().unwrap_or_default();
        let mut peaks_by_day: HashMap<String, (u64, u64)> = if dates.is_empty() {
            HashMap::new()
        } else {
            db.peaks_checked(&first, &last)?
                .into_iter()
                .map(|(d, k, c)| (d, (k, c)))
                .collect()
        };
        let mut apps_by_day = if dates.is_empty() {
            HashMap::new()
        } else {
            db.apps_by_day_checked(&first, &last)?
        };
        if db.read_degraded() {
            return Err("主数据库读取已降级为本地离线缓冲，备份可能不完整，已拒绝生成".into());
        }
        for day in days {
            peaks_by_day.insert(day.date.clone(), day.peaks);
            apps_by_day.insert(day.date, day.apps);
        }
        let metadata: Vec<_> = dates
            .into_iter()
            .map(|date| DayMetadata {
                apps: apps_by_day.remove(&date).unwrap_or_default(),
                peak_kps: peaks_by_day.get(&date).map(|p| p.0).unwrap_or(0),
                peak_cps: peaks_by_day.get(&date).map(|p| p.1).unwrap_or(0),
                date,
            })
            .collect();
        drop(db);
        let activity = self.activity.lock();
        let foreground = self.foreground.snapshot()?;
        let network_pending = self.network.has_pending();
        let network = self.network.snapshot()?;
        let unflushed = unflushed || network_pending;
        #[derive(serde::Serialize)]
        struct Backup<A: serde::Serialize, F: serde::Serialize, N: serde::Serialize> {
            schema: &'static str,
            exported_at: String,
            legacy: Value,
            activity: A,
            metadata: Vec<DayMetadata>,
            foreground: F,
            network: N,
            unflushed_snapshot: bool,
            save_error: Option<String>,
        }
        serde_json::to_string_pretty(&Backup {
            schema: "flowdesk-desktop/v1",
            exported_at: Local::now().to_rfc3339(),
            legacy,
            activity: activity.snapshot_rows(&pending),
            metadata,
            foreground,
            network,
            unflushed_snapshot: unflushed,
            save_error,
        })
        .map_err(|e| e.to_string())
    }
}
