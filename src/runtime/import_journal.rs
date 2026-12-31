use super::*;

#[cfg(test)]
mod tests;

/// Durable checkpoint for a multi-store import. A Merge import touches the day
/// database, daily metadata, activity and foreground stores in separate
/// transactions; if a later stage fails, retrying the identical request must
/// skip the stages that already committed instead of adding them twice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ImportJournal {
    pub(super) signature: String,
    pub(super) mode: String,
    pub(super) completed: Vec<String>,
    /// Merge stage whose commit was started but not yet confirmed in the
    /// journal. Legacy journals omit this field and load as `None`.
    #[serde(default)]
    pub(super) pending_stage: Option<String>,
    /// Identity of this import attempt, stable across retries of the same
    /// journal. Used to derive idempotency keys for database operations that
    /// can be retried after an ambiguous failure. Legacy journals omit it.
    #[serde(default)]
    pub(super) import_id: String,
}

/// Error returned by one import stage. `may_have_committed` distinguishes an
/// atomic local store rollback from a partially committed remote Merge.
pub(super) struct ImportStageError {
    pub(super) message: String,
    pub(super) may_have_committed: bool,
}

impl From<String> for ImportStageError {
    fn from(message: String) -> Self {
        Self {
            message,
            may_have_committed: false,
        }
    }
}

impl ImportJournal {
    fn is_done(&self, stage: &str) -> bool {
        self.completed.iter().any(|done| done == stage)
    }
}

impl Runtime {
    fn next_import_id() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_IMPORT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = NEXT_IMPORT_ID.fetch_add(1, Ordering::Relaxed);
        format!("{:x}-{:x}-{:x}", std::process::id(), nanos, seq)
    }

    fn import_mode_name(mode: ImportMode) -> &'static str {
        match mode {
            ImportMode::Overwrite => "overwrite",
            ImportMode::Merge => "merge",
        }
    }

    pub(super) fn import_signature(text: &str, mode: ImportMode) -> String {
        let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
        let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
        for &byte in text.as_bytes() {
            h1 ^= byte as u64;
            h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
            h2 = h2.rotate_left(5) ^ byte as u64;
            h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        format!(
            "{}:{}:{:016x}{:016x}",
            Self::import_mode_name(mode),
            text.len(),
            h1,
            h2
        )
    }

    fn import_journal_path(&self) -> Option<PathBuf> {
        if self.data_dir.as_os_str().is_empty() {
            None
        } else {
            Some(self.data_dir.join("import_journal.json"))
        }
    }

    fn persist_import_journal_at(
        path: Option<&Path>,
        journal: Option<&ImportJournal>,
    ) -> Result<(), String> {
        let Some(path) = path else {
            return Ok(());
        };
        match journal {
            Some(journal) => {
                let serialized =
                    serde_json::to_string(journal).map_err(|e| e.to_string())?;
                let tmp = path.with_extension("json.tmp");
                let mut file = std::fs::File::create(&tmp)
                    .map_err(|e| format!("写入导入日志失败：{e}"))?;
                file.write_all(serialized.as_bytes())
                    .map_err(|e| format!("写入导入日志失败：{e}"))?;
                file.sync_all()
                    .map_err(|e| format!("同步导入日志失败：{e}"))?;
                drop(file);
                // `std::fs::rename` replaces an existing target atomically on
                // Windows as well; never delete the old journal first or a
                // failed rename leaves no checkpoint at all.
                if let Err(error) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("提交导入日志失败：{error}"));
                }
                Ok(())
            }
            None => {
                if path.exists() {
                    std::fs::remove_file(path).map_err(|e| format!("清除导入日志失败：{e}"))?;
                }
                Ok(())
            }
        }
    }

    /// Resume the checkpoint for the same backup/mode, or start a new one.
    pub(super) fn prepare_import_journal(
        &self,
        signature: &str,
        mode: ImportMode,
    ) -> Result<ImportJournal, String> {
        let mode_name = Self::import_mode_name(mode);
        let path = self.import_journal_path();
        let mut guard = self.import_journal.lock();
        if guard.is_none() {
            if let Some(path) = path.as_deref() {
                if path.exists() {
                    match std::fs::read_to_string(path)
                        .map_err(|e| e.to_string())
                        .and_then(|text| serde_json::from_str::<ImportJournal>(&text).map_err(|e| e.to_string()))
                    {
                        Ok(journal) => *guard = Some(journal),
                        Err(err) => twarn!(
                            "runtime",
                            "忽略损坏的导入日志 {}：{}",
                            path.display(),
                            err
                        ),
                    }
                }
            }
        }
        if let Some(existing) = (*guard).clone() {
            if existing.signature == signature && existing.mode == mode_name {
                let mut resumed = existing;
                let mut changed = false;
                if resumed.import_id.is_empty() {
                    resumed.import_id = Self::next_import_id();
                    changed = true;
                }
                if let Some(stage) = resumed.pending_stage.clone() {
                    if mode == ImportMode::Merge {
                        return Err(format!(
                            "上次合并导入在阶段 {stage} 完成前中断，无法确认该阶段是否已写入；请确认数据后改用覆盖导入（Overwrite）重试"
                        ));
                    }
                    resumed.pending_stage = None;
                    changed = true;
                }
                if changed {
                    Self::persist_import_journal_at(path.as_deref(), Some(&resumed))?;
                    *guard = Some(resumed.clone());
                }
                return Ok(resumed);
            }
        }
        let fresh = ImportJournal {
            signature: signature.to_string(),
            mode: mode_name.to_string(),
            completed: Vec::new(),
            pending_stage: None,
            import_id: Self::next_import_id(),
        };
        Self::persist_import_journal_at(path.as_deref(), Some(&fresh))?;
        *guard = Some(fresh.clone());
        Ok(fresh)
    }

    pub(super) fn run_import_stage<F>(
        &self,
        journal: &mut ImportJournal,
        stage: &str,
        mode: ImportMode,
        commit: F,
    ) -> Result<(), String>
    where
        F: FnOnce() -> Result<(), ImportStageError>,
    {
        if journal.is_done(stage) {
            return Ok(());
        }
        if mode == ImportMode::Merge {
            // Persist intent before the non-idempotent stage commits so a
            // crash between commit and completion cannot be auto-retried.
            journal.pending_stage = Some(stage.to_string());
            if let Err(error) = Self::persist_import_journal_at(
                self.import_journal_path().as_deref(),
                Some(journal),
            ) {
                journal.pending_stage = None;
                return Err(error);
            }
            *self.import_journal.lock() = Some(journal.clone());
        }
        match commit() {
            Ok(()) => {
                if !journal.is_done(stage) {
                    journal.completed.push(stage.to_string());
                }
                journal.pending_stage = None;
                *self.import_journal.lock() = Some(journal.clone());
                if self.take_journal_completion_failure(stage) {
                    return Err(format!(
                        "写入导入日志失败：阶段 {stage} 完成记录落盘中断"
                    ));
                }
                Self::persist_import_journal_at(
                    self.import_journal_path().as_deref(),
                    Some(journal),
                )
            }
            Err(error) => {
                // A confirmed rollback can clear the pending intent so an
                // explicit retry resumes from completed stages. A remote
                // failure that may have committed some dates must keep the
                // intent: repeating the same Merge would double-apply them.
                if journal.pending_stage.is_some() && !error.may_have_committed {
                    journal.pending_stage = None;
                    *self.import_journal.lock() = Some(journal.clone());
                    if let Err(clear_error) = Self::persist_import_journal_at(
                        self.import_journal_path().as_deref(),
                        Some(journal),
                    ) {
                        twarn!(
                            "runtime",
                            "导入阶段 {} 失败后清除预写日志失败：{}",
                            stage,
                            clear_error
                        );
                    }
                }
                Err(error.message)
            }
        }
    }

    #[cfg(test)]
    fn take_journal_completion_failure(&self, stage: &str) -> bool {
        let mut hook = self.journal_completion_failure.lock();
        if hook.as_deref() == Some(stage) {
            *hook = None;
            true
        } else {
            false
        }
    }

    #[cfg(not(test))]
    fn take_journal_completion_failure(&self, _stage: &str) -> bool {
        false
    }

    /// Remove the completed checkpoint from disk before dropping the
    /// in-memory copy. On failure the journal stays tracked so a retry can
    /// remove it instead of treating the completed record as a fresh import.
    pub(super) fn clear_import_journal(&self) -> Result<(), String> {
        #[cfg(test)]
        if take_journal_clear_failure() {
            return Err("清除导入日志失败：injected".into());
        }
        Self::persist_import_journal_at(self.import_journal_path().as_deref(), None)?;
        *self.import_journal.lock() = None;
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_JOURNAL_CLEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn fail_next_journal_clear_for_test() {
    FAIL_NEXT_JOURNAL_CLEAR.with(|flag| flag.set(true));
}

#[cfg(test)]
fn take_journal_clear_failure() -> bool {
    FAIL_NEXT_JOURNAL_CLEAR.with(|flag| flag.replace(false))
}
