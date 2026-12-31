use super::*;

/// In-memory backend that fails upserts for one configured date, so we can
/// verify a partially failed reconnect sync keeps the unsynced dates dirty.
pub(super) struct FailingBackend {
    pub(super) fail_date: String,
    pub(super) data: std::sync::Mutex<HashMap<String, HashMap<String, u64>>>,
}

impl DatabaseBackend for FailingBackend {
    fn get_stats_for_day(&self, date: &str) -> Result<HashMap<String, u64>, String> {
        Ok(self
            .data
            .lock()
            .unwrap()
            .get(date)
            .cloned()
            .unwrap_or_default())
    }
    fn get_stats_for_range(&self, _s: &str, _e: &str) -> Result<HashMap<String, u64>, String> {
        Ok(HashMap::new())
    }
    fn upsert_day_stats(&self, date: &str, data: &HashMap<String, u64>) -> Result<(), String> {
        if date == self.fail_date {
            return Err("simulated backup failure".into());
        }
        self.data
            .lock()
            .unwrap()
            .insert(date.to_string(), data.clone());
        Ok(())
    }
    fn merge_incremental_stats(
        &self,
        _d: &str,
        _data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn upsert_daily_summary(&self, _d: &str, _k: u64, _c: u64) -> Result<(), String> {
        Ok(())
    }
    fn replace_daily_summary(&self, _d: &str, _k: u64, _c: u64) -> Result<(), String> {
        Ok(())
    }
    fn upsert_daily_app_stats(
        &self,
        _d: &str,
        _s: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn export_to_json(
        &self,
        _f: &str,
        _s: Option<&str>,
        _e: Option<&str>,
        _p: &ExportProgress,
    ) -> Result<String, String> {
        Ok("{}".into())
    }
    fn import_from_json(&mut self, _j: &str, _m: ImportMode) -> Result<(), ImportFailure> {
        Ok(())
    }
    fn try_ping(&self) -> Result<(), String> {
        Ok(())
    }
    fn backend_type(&self) -> BackendType {
        BackendType::Sqlite
    }
}

#[derive(Default)]
pub(super) struct FakeState {
    pub(super) days: HashMap<String, HashMap<String, u64>>,
    pub(super) summaries: HashMap<String, (u64, u64)>,
    pub(super) apps: HashMap<String, HashMap<String, (u64, u64)>>,
    pub(super) mirrored_dates: HashSet<String>,
    pub(super) applied_ops: HashSet<String>,
    pub(super) fail_writes: HashSet<String>,
    pub(super) fail_all_writes: bool,
    pub(super) fail_import: bool,
    pub(super) fail_import_remote: bool,
    pub(super) fail_import_app_after_apply: bool,
    pub(super) fail_reads: bool,
    pub(super) ping_ok: bool,
    pub(super) read_calls: usize,
    pub(super) dates_read_calls: usize,
    pub(super) write_calls: usize,
    pub(super) ping_calls: usize,
    pub(super) batch_read_calls: usize,
    pub(super) batch_write_calls: usize,
    pub(super) export_gate: Option<(
        std::sync::mpsc::Sender<()>,
        std::sync::mpsc::Receiver<()>,
    )>,
    pub(super) export_completed: usize,
}

/// Test gate returned by [`FakeBackend::gate_next_export`]: wait for the next
/// export to enter the backend, then release it.
pub struct ExportGate {
    entered: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
}

impl ExportGate {
    pub fn wait_entered(&self) {
        self.entered
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("export did not reach the fake backend gate");
    }

    pub fn release(self) {
        let _ = self.release.send(());
    }
}

#[derive(Clone)]
pub struct FakeBackend {
    pub(super) kind: BackendType,
    pub(super) identity: String,
    pub(super) state: std::sync::Arc<std::sync::Mutex<FakeState>>,
}

pub fn database_with_fake_backends(
    primary: FakeBackend,
    fallback: FakeBackend,
) -> Database {
    Database {
        inner: Box::new(primary),
        fallback: Some(Box::new(fallback)),
        disconnected: false,
        primary_offline: false,
        dirty_dates: HashSet::new(),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    }
}

impl FakeBackend {
    pub fn new(kind: BackendType) -> Self {
        let state = FakeState {
            ping_ok: true,
            ..Default::default()
        };
        let identity = match kind {
            BackendType::Sqlite => "fake:sqlite".to_string(),
            BackendType::MongoDb => "fake:mongodb".to_string(),
        };
        Self {
            kind,
            identity,
            state: std::sync::Arc::new(std::sync::Mutex::new(state)),
        }
    }
    pub fn seed_day(
        &self,
        date: &str,
        counts: HashMap<String, u64>,
        peaks: Option<(u64, u64)>,
        apps: HashMap<String, HashMap<String, (u64, u64)>>,
    ) {
        let mut s = self.state.lock().unwrap();
        s.days.insert(date.to_string(), counts);
        if let Some(p) = peaks {
            s.summaries.insert(date.to_string(), p);
        }
        if let Some(a) = apps.get(date) {
            s.apps.insert(date.to_string(), a.clone());
        }
    }
    pub fn set_fail_write(&self, date: &str, fail: bool) {
        let mut s = self.state.lock().unwrap();
        if fail {
            s.fail_writes.insert(date.to_string());
        } else {
            s.fail_writes.remove(date);
        }
    }
    pub fn set_fail_import(&self, fail: bool) {
        self.state.lock().unwrap().fail_import = fail;
    }
    pub fn set_fail_import_remote(&self, fail: bool) {
        self.state.lock().unwrap().fail_import_remote = fail;
    }
    pub fn set_fail_import_app_after_apply(&self, fail: bool) {
        self.state.lock().unwrap().fail_import_app_after_apply = fail;
    }
    pub fn set_fail_all_writes(&self, fail: bool) {
        self.state.lock().unwrap().fail_all_writes = fail;
    }
    pub fn set_fail_reads(&self, fail: bool) {
        self.state.lock().unwrap().fail_reads = fail;
    }
    pub fn set_ping_ok(&self, ok: bool) {
        self.state.lock().unwrap().ping_ok = ok;
    }
    pub fn day(&self, date: &str) -> HashMap<String, u64> {
        self.state
            .lock()
            .unwrap()
            .days
            .get(date)
            .cloned()
            .unwrap_or_default()
    }
    pub fn has_day(&self, date: &str) -> bool {
        self.state.lock().unwrap().days.contains_key(date)
    }
    pub fn read_calls(&self) -> usize {
        self.state.lock().unwrap().read_calls
    }
    pub fn dates_read_calls(&self) -> usize {
        self.state.lock().unwrap().dates_read_calls
    }
    pub fn write_calls(&self) -> usize {
        self.state.lock().unwrap().write_calls
    }
    pub fn ping_calls(&self) -> usize {
        self.state.lock().unwrap().ping_calls
    }
    pub fn batch_read_calls(&self) -> usize {
        self.state.lock().unwrap().batch_read_calls
    }
    pub fn batch_write_calls(&self) -> usize {
        self.state.lock().unwrap().batch_write_calls
    }
    /// Block the next export inside the backend after it has acquired the
    /// database lock; returns a gate to observe entry and release it.
    pub fn gate_next_export(&self) -> ExportGate {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        self.state.lock().unwrap().export_gate = Some((entered_tx, release_rx));
        ExportGate {
            entered: entered_rx,
            release: release_tx,
        }
    }
    pub fn completed_exports(&self) -> usize {
        self.state.lock().unwrap().export_completed
    }
}

impl FakeBackend {
    pub fn write_allowed(&self, date: &str) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.write_calls += 1;
        if s.fail_all_writes || s.fail_writes.contains(date) {
            Err(format!("simulated write failure for {date}"))
        } else {
            Ok(())
        }
    }
    pub fn read_allowed(&self) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.read_calls += 1;
        if s.fail_reads {
            Err("simulated read failure".into())
        } else {
            Ok(())
        }
    }
}

impl DatabaseBackend for FakeBackend {
    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        self.state.lock().unwrap().batch_read_calls += 1;
        let mut rows = Vec::with_capacity(dates.len());
        for date in dates {
            rows.push(DayRow {
                date: date.clone(),
                counts: self.get_stats_for_day(date)?,
                peaks: self.get_daily_summary(date)?.unwrap_or((0, 0)),
                apps: self.get_daily_app_stats_range(date, date)?,
            });
        }
        Ok(rows)
    }
    fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
        self.state.lock().unwrap().batch_write_calls += 1;
        for row in rows {
            self.upsert_day_snapshot(&row.date, &row.counts, row.peaks, &row.apps)?;
        }
        Ok(())
    }
    fn get_stats_for_day(&self, date: &str) -> Result<HashMap<String, u64>, String> {
        self.read_allowed()?;
        Ok(self.day(date))
    }
    fn get_stats_for_range(&self, start: &str, end: &str) -> Result<HashMap<String, u64>, String> {
        self.read_allowed()?;
        let s = self.state.lock().unwrap();
        let mut out = HashMap::new();
        for (date, counts) in &s.days {
            if date.as_str() >= start && date.as_str() <= end {
                for (k, v) in counts {
                    *out.entry(k.clone()).or_insert(0) += *v;
                }
            }
        }
        Ok(out)
    }
    fn get_daily_totals(&self, start: &str, end: &str) -> Result<Vec<(String, u64)>, String> {
        self.read_allowed()?;
        let s = self.state.lock().unwrap();
        let mut out: Vec<(String, u64)> = s
            .days
            .iter()
            .filter(|(d, _)| d.as_str() >= start && d.as_str() <= end)
            .map(|(d, c)| (d.clone(), c.values().sum()))
            .collect();
        out.sort();
        Ok(out)
    }
    fn get_dates(&self) -> Result<Vec<String>, String> {
        self.read_allowed()?;
        let mut s = self.state.lock().unwrap();
        s.dates_read_calls += 1;
        let mut dates: Vec<String> = s.days.keys().cloned().collect();
        dates.sort();
        Ok(dates)
    }
    fn upsert_day_stats(&self, date: &str, data: &HashMap<String, u64>) -> Result<(), String> {
        self.write_allowed(date)?;
        let mut s = self.state.lock().unwrap();
        if data.is_empty() {
            s.days.remove(date);
        } else {
            s.days.insert(date.to_string(), data.clone());
        }
        Ok(())
    }
    fn upsert_day_snapshot(
        &self,
        date: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_allowed(date)?;
        let mut s = self.state.lock().unwrap();
        if data.is_empty() {
            s.days.remove(date);
        } else {
            s.days.insert(date.to_string(), data.clone());
        }
        s.summaries.insert(date.to_string(), peaks);
        if apps.is_empty() {
            s.apps.remove(date);
        } else {
            s.apps.insert(date.to_string(), apps.clone());
        }
        Ok(())
    }
    fn merge_incremental_stats(
        &self,
        date: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        self.write_allowed(date)?;
        let mut s = self.state.lock().unwrap();
        let entry = s.days.entry(date.to_string()).or_default();
        for (k, v) in data {
            *entry.entry(k.clone()).or_insert(0) += *v;
        }
        Ok(())
    }
    fn upsert_daily_summary(&self, date: &str, kps: u64, cps: u64) -> Result<(), String> {
        self.write_allowed(date)?;
        let mut s = self.state.lock().unwrap();
        let entry = s.summaries.entry(date.to_string()).or_insert((0, 0));
        entry.0 = entry.0.max(kps);
        entry.1 = entry.1.max(cps);
        Ok(())
    }
    fn replace_daily_summary(&self, date: &str, kps: u64, cps: u64) -> Result<(), String> {
        self.write_allowed(date)?;
        self.state
            .lock()
            .unwrap()
            .summaries
            .insert(date.to_string(), (kps, cps));
        Ok(())
    }
    fn get_daily_summary(&self, date: &str) -> Result<Option<(u64, u64)>, String> {
        self.read_allowed()?;
        Ok(self.state.lock().unwrap().summaries.get(date).copied())
    }
    fn get_daily_summary_range(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        self.read_allowed()?;
        let s = self.state.lock().unwrap();
        let mut out: Vec<(String, u64, u64)> = s
            .summaries
            .iter()
            .filter(|(d, _)| d.as_str() >= start && d.as_str() <= end)
            .map(|(d, (a, b))| (d.clone(), *a, *b))
            .collect();
        out.sort();
        Ok(out)
    }
    fn upsert_daily_app_stats(
        &self,
        date: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_allowed(date)?;
        let mut s = self.state.lock().unwrap();
        if app_stats.is_empty() {
            s.apps.remove(date);
        } else {
            s.apps.insert(date.to_string(), app_stats.clone());
        }
        Ok(())
    }
    fn import_daily_app_stats(
        &self,
        date: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date, app_stats),
            ImportMode::Merge => {
                self.write_allowed(date)?;
                let mut s = self.state.lock().unwrap();
                let entry = s.apps.entry(date.to_string()).or_default();
                for (app, &(keys, clicks)) in app_stats {
                    let e = entry.entry(app.clone()).or_insert((0, 0));
                    e.0 += keys;
                    e.1 += clicks;
                }
                Ok(())
            }
        }
    }
    fn import_daily_app_stats_with_op(
        &self,
        date: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        if mode == ImportMode::Overwrite {
            return self.upsert_daily_app_stats(date, app_stats);
        }
        let already_applied = {
            let s = self.state.lock().unwrap();
            s.applied_ops.contains(op_id)
        };
        if already_applied {
            return Ok(());
        }
        self.write_allowed(date)?;
        let ambiguous = self.state.lock().unwrap().fail_import_app_after_apply;
        let mut s = self.state.lock().unwrap();
        let entry = s.apps.entry(date.to_string()).or_default();
        for (app, &(keys, clicks)) in app_stats {
            let e = entry.entry(app.clone()).or_insert((0, 0));
            e.0 += keys;
            e.1 += clicks;
        }
        s.applied_ops.insert(op_id.to_string());
        if ambiguous {
            return Err("simulated ambiguous app stats failure".into());
        }
        Ok(())
    }
    fn get_daily_app_stats_range(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        self.read_allowed()?;
        let s = self.state.lock().unwrap();
        let mut out = HashMap::new();
        for (date, apps) in &s.apps {
            if date.as_str() >= start && date.as_str() <= end {
                for (app, (k, c)) in apps {
                    let e = out.entry(app.clone()).or_insert((0, 0));
                    e.0 += k;
                    e.1 += c;
                }
            }
        }
        Ok(out)
    }
    fn export_to_json(
        &self,
        _f: &str,
        start: Option<&str>,
        end: Option<&str>,
        p: &ExportProgress,
    ) -> Result<String, String> {
        if p.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        let gate = self.state.lock().unwrap().export_gate.take();
        if let Some((entered_tx, release_rx)) = gate {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
        }
        if p.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        self.read_allowed()?;
        let backend = match self.kind {
            BackendType::Sqlite => "sqlite",
            BackendType::MongoDb => "mongodb",
        };
        let mut s = self.state.lock().unwrap();
        let mut records = serde_json::Map::new();
        for (date, counts) in &s.days {
            if start.is_some_and(|start| date.as_str() < start)
                || end.is_some_and(|end| date.as_str() > end)
            {
                continue;
            }
            records.insert(
                date.clone(),
                serde_json::to_value(counts).map_err(|e| e.to_string())?,
            );
        }
        let body = serde_json::json!({
            "backend": backend,
            "exported_at": "1970-01-01T00:00:00",
            "records": records,
        })
        .to_string();
        s.export_completed += 1;
        Ok(body)
    }
    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
        {
            let s = self.state.lock().unwrap();
            if s.fail_import_remote {
                return Err(ImportFailure::remote("simulated remote import failure"));
            }
            if s.fail_import {
                return Err(ImportFailure::local("simulated import failure"));
            }
        }
        let value: serde_json::Value = serde_json::from_str(json_str)
            .map_err(|e| ImportFailure::local(e.to_string()))?;
        let records = value
            .get("records")
            .and_then(|r| r.as_object())
            .ok_or_else(|| ImportFailure::local("missing records".to_string()))?;
        let mut entries: Vec<_> = records.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        for (date, cols) in entries {
            self.write_allowed(date).map_err(|e| {
                if self.kind == BackendType::MongoDb {
                    // A remote write failure can happen after earlier dates
                    // were already replaced/merged.
                    ImportFailure::remote_partial(e)
                } else {
                    ImportFailure::local(e)
                }
            })?;
            let incoming: HashMap<String, u64> = serde_json::from_value(cols.clone())
                .map_err(|e| ImportFailure::local(e.to_string()))?;
            let mut s = self.state.lock().unwrap();
            match mode {
                ImportMode::Overwrite => {
                    s.days.insert(date.clone(), incoming);
                }
                ImportMode::Merge => {
                    let entry = s.days.entry(date.clone()).or_default();
                    for (k, v) in incoming {
                        *entry.entry(k).or_insert(0) += v;
                    }
                }
            }
        }
        Ok(())
    }
    fn try_ping(&self) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.ping_calls += 1;
        if s.ping_ok {
            Ok(())
        } else {
            Err("simulated ping failure".into())
        }
    }
    fn backend_type(&self) -> BackendType {
        self.kind
    }
    fn identity(&self) -> String {
        self.identity.clone()
    }
    fn mark_day_mirrored(&self, date: &str) -> Result<(), String> {
        self.state
            .lock()
            .unwrap()
            .mirrored_dates
            .insert(date.to_string());
        Ok(())
    }
    fn is_day_mirrored(&self, date: &str) -> Result<bool, String> {
        Ok(self.state.lock().unwrap().mirrored_dates.contains(date))
    }
    fn clear_all(&self) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.days.clear();
        s.summaries.clear();
        s.apps.clear();
        s.mirrored_dates.clear();
        s.applied_ops.clear();
        Ok(())
    }
    fn clear_day(&self, date: &str) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.days.remove(date);
        s.summaries.remove(date);
        s.apps.remove(date);
        s.mirrored_dates.remove(date);
        Ok(())
    }
}

pub(super) fn temp_data_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
