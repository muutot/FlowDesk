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
}

impl ImportJournal {
pub(super)     fn is_done(&self, stage: &str) -> bool {
        self.completed.iter().any(|done| done == stage)
    }
}

impl Runtime {
pub(super)     fn import_mode_name(mode: ImportMode) -> &'static str {
        match mode {
            ImportMode::Overwrite => "overwrite",
            ImportMode::Merge => "merge",
        }
    }

pub(super)     fn import_signature(text: &str, mode: ImportMode) -> String {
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

pub(super)     fn import_journal_path(&self) -> Option<PathBuf> {
        if self.data_dir.as_os_str().is_empty() {
            None
        } else {
            Some(self.data_dir.join("import_journal.json"))
        }
    }

pub(super)     fn persist_import_journal_at(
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
pub(super)     fn prepare_import_journal(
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
                if let Some(stage) = &existing.pending_stage {
                    if mode == ImportMode::Merge {
                        return Err(format!(
                            "上次合并导入在阶段 {stage} 完成前中断，无法确认该阶段是否已写入；请确认数据后改用覆盖导入（Overwrite）重试"
                        ));
                    }
                    let mut cleared = existing.clone();
                    cleared.pending_stage = None;
                    Self::persist_import_journal_at(path.as_deref(), Some(&cleared))?;
                    *guard = Some(cleared.clone());
                    return Ok(cleared);
                }
                return Ok(existing);
            }
        }
        let fresh = ImportJournal {
            signature: signature.to_string(),
            mode: mode_name.to_string(),
            completed: Vec::new(),
            pending_stage: None,
        };
        Self::persist_import_journal_at(path.as_deref(), Some(&fresh))?;
        *guard = Some(fresh.clone());
        Ok(fresh)
    }

pub(super)     fn run_import_stage<F>(
        &self,
        journal: &mut ImportJournal,
        stage: &str,
        mode: ImportMode,
        commit: F,
    ) -> Result<(), String>
    where
        F: FnOnce() -> Result<(), String>,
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
                // The stage transaction failed before committing; clear the
                // unconfirmed intent so an explicit retry can resume from the
                // previously completed stages.
                if journal.pending_stage.is_some() {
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
                Err(error)
            }
        }
    }

    #[cfg(test)]
pub(super)     fn take_journal_completion_failure(&self, stage: &str) -> bool {
        let mut hook = self.journal_completion_failure.lock();
        if hook.as_deref() == Some(stage) {
            *hook = None;
            true
        } else {
            false
        }
    }

    #[cfg(not(test))]
pub(super)     fn take_journal_completion_failure(&self, _stage: &str) -> bool {
        false
    }

pub(super)     fn clear_import_journal(&self) {
        *self.import_journal.lock() = None;
        if let Err(err) =
            Self::persist_import_journal_at(self.import_journal_path().as_deref(), None)
        {
            twarn!("runtime", "清除导入日志失败：{}", err);
        }
    }
}
