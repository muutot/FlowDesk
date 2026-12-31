use super::*;

/// One offline write buffered in the local fallback while the remote primary
/// was unavailable. Replayed in order on reconnect; absolute full-day writes
/// keep retries idempotent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum PendingPrimaryWrite {
    Snapshot {
        date: String,
        data: HashMap<String, u64>,
        peaks: (u64, u64),
        apps: HashMap<String, (u64, u64)>,
    },
    Counts {
        date: String,
        data: HashMap<String, u64>,
    },
    Increment {
        date: String,
        data: HashMap<String, u64>,
    },
    Summary {
        date: String,
        peaks: (u64, u64),
        mode: ImportMode,
    },
    AppStats {
        date: String,
        apps: HashMap<String, (u64, u64)>,
    },
    ImportAppStats {
        date: String,
        apps: HashMap<String, (u64, u64)>,
        mode: ImportMode,
        /// Durable idempotency key generated when the operation is first
        /// attempted. Legacy journal entries may omit it.
        #[serde(default)]
        op_id: Option<String>,
    },
}

/// Generate a unique idempotency key for one buffered remote operation.
pub(super) fn next_op_id() -> String {
    static NEXT_OP_ID: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = NEXT_OP_ID.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{:x}", std::process::id(), nanos, seq)
}

impl PendingPrimaryWrite {
    pub(crate) fn date(&self) -> &str {
        match self {
            Self::Snapshot { date, .. }
            | Self::Counts { date, .. }
            | Self::Increment { date, .. }
            | Self::Summary { date, .. }
            | Self::AppStats { date, .. }
            | Self::ImportAppStats { date, .. } => date,
        }
    }

    pub(super) fn replay(&self, primary: &dyn DatabaseBackend) -> Result<(), String> {
        match self {
            Self::Snapshot {
                date,
                data,
                peaks,
                apps,
            } => primary.upsert_day_snapshot(date, data, *peaks, apps),
            Self::Counts { date, data } => primary.upsert_day_stats(date, data),
            Self::Increment { date, data } => primary.merge_incremental_stats(date, data),
            Self::Summary { date, peaks, mode } => {
                primary.import_daily_summary(date, peaks.0, peaks.1, *mode)
            }
            Self::AppStats { date, apps } => primary.upsert_daily_app_stats(date, apps),
            Self::ImportAppStats {
                date,
                apps,
                mode,
                op_id,
            } => match op_id {
                Some(op_id) => primary.import_daily_app_stats_with_op(date, apps, *mode, op_id),
                None => primary.import_daily_app_stats(date, apps, *mode),
            },
        }
    }
}

/// Durable copy of the unsynced state so a restart does not strand fallback
/// writes or backup dirty dates. Persisted beside config/databases whenever a
/// data directory is supplied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SyncJournal {
    pub(crate) backend: String,
    /// Target identity of the primary+fallback at the time the journal was
    /// written. Legacy journals omit it and are loaded for compatibility.
    #[serde(default)]
    pub(crate) identity: String,
    pub(crate) dirty_dates: Vec<String>,
    pub(crate) pending_primary: Vec<PendingPrimaryWrite>,
}

impl Database {
    /// Identity of the current primary+fallback target pair. Stored in the
    /// sync journal so pending writes are never replayed into a different
    /// database, table or secure device after a config change.
    pub(super) fn journal_identity(&self) -> String {
        let primary = self.inner.identity();
        let fallback = self
            .fallback
            .as_ref()
            .map(|fb| fb.identity())
            .unwrap_or_default();
        format!("{primary}|{fallback}")
    }

    /// Replay any durable unsynced state loaded from the journal before the
    /// runtime starts reading today's base. A MongoDB primary must replay
    /// before use, but a local SQLite primary is already authoritative and
    /// usable, so its best-effort backup sync is deferred to the save loop to
    /// keep startup off the network.
    pub(super) fn reconcile_persisted_sync(&mut self) {
        if !self.needs_sync() {
            return;
        }
        if self.inner.backend_type() == BackendType::Sqlite {
            tinfo!(
                "database",
                "Deferring persisted backup sync until the next save cycle"
            );
            return;
        }
        tinfo!("database", "Reconciling persisted sync state on startup...");
        self.try_reconnect();
    }

    pub(super) fn load_sync_journal(&mut self) -> Result<(), String> {
        let Some(path) = self.journal_path.as_deref() else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                let msg = format!("Failed to read sync journal {}: {}", path.display(), e);
                twarn!("database", "{}", msg);
                return Err(msg);
            }
        };
        let journal: SyncJournal = match serde_json::from_str(&text) {
            Ok(journal) => journal,
            Err(e) => {
                let corrupt = path.with_extension("json.corrupt");
                if let Err(rename_err) = std::fs::rename(path, &corrupt) {
                    twarn!(
                        "database",
                        "Failed to preserve corrupt sync journal {}: {}",
                        path.display(),
                        rename_err
                    );
                }
                let msg = format!(
                    "Corrupt sync journal {} (kept as {}): {}",
                    path.display(),
                    corrupt.display(),
                    e
                );
                twarn!("database", "{}", msg);
                return Err(msg);
            }
        };
        if journal.backend != Self::backend_name(self.inner.backend_type()) {
            let msg = format!(
                "Refusing sync journal for backend '{}' (active '{}'); file kept at {}",
                journal.backend,
                Self::backend_name(self.inner.backend_type()),
                path.display()
            );
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if !journal.identity.is_empty() && journal.identity != self.journal_identity() {
            let msg = format!(
                "Refusing sync journal written for a different target ({}) than the active one ({}); file kept at {}",
                journal.identity,
                self.journal_identity(),
                path.display()
            );
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if journal.identity.is_empty() {
            twarn!(
                "database",
                "Loading legacy sync journal {} without a target identity",
                path.display()
            );
        }
        self.dirty_dates.extend(journal.dirty_dates);
        self.pending_primary.extend(journal.pending_primary);
        if !self.pending_primary.is_empty() {
            if self.inner.backend_type() == BackendType::MongoDb {
                self.primary_offline = true;
            }
            self.disconnected = true;
        }
        if !self.dirty_dates.is_empty() {
            self.disconnected = true;
        }
        tinfo!(
            "database",
            "Loaded sync journal: {} dirty date(s), {} pending write(s)",
            self.dirty_dates.len(),
            self.pending_primary.len()
        );
        Ok(())
    }

    pub(super) fn persist_sync_state(&self) -> Result<(), String> {
        let Some(path) = self.journal_path.as_deref() else {
            return Ok(());
        };
        if self.dirty_dates.is_empty() && self.pending_primary.is_empty() {
            return match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => {
                    let msg = format!("Failed to remove sync journal {}: {}", path.display(), e);
                    twarn!("database", "{}", msg);
                    Err(msg)
                }
            };
        }
        let mut dirty_dates: Vec<String> = self.dirty_dates.iter().cloned().collect();
        dirty_dates.sort();
        let journal = SyncJournal {
            backend: Self::backend_name(self.inner.backend_type()).to_string(),
            identity: self.journal_identity(),
            dirty_dates,
            pending_primary: self.pending_primary.clone(),
        };
        let text = match serde_json::to_string(&journal) {
            Ok(text) => text,
            Err(e) => {
                let msg = format!("Failed to serialize sync journal: {}", e);
                terror!("database", "{}", msg);
                return Err(msg);
            }
        };
        let tmp = path.with_extension("json.tmp");
        // Write a synced temp file and atomically rename it over the journal.
        // `std::fs::rename` replaces an existing destination on both Unix and
        // Windows, so the old journal is never removed before the new one is
        // committed. On failure the .tmp file is kept for diagnosis.
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_result {
            let msg = format!("Failed to write sync journal {}: {}", tmp.display(), e);
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if let Err(e) = std::fs::rename(&tmp, path) {
            let msg = format!("Failed to commit sync journal {}: {}", path.display(), e);
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        Ok(())
    }

    /// Persist the journal and keep the database degraded when the write
    /// fails, so a later reconnect retries instead of losing replay state.
    pub(super) fn persist_sync_state_or_degrade(&mut self, remote_failure: bool) -> bool {
        match self.persist_sync_state() {
            Ok(()) => true,
            Err(_) => {
                self.disconnected = true;
                if remote_failure {
                    self.mark_remote_failure();
                }
                false
            }
        }
    }

}

impl Database {
    /// Try primary; on failure write to fallback and mark disconnected.
    /// When SQLite is primary and MongoDB is backup, always writes to both.
    /// `date` records which day was modified so reconnect sync is incremental.
    ///
    /// Semantics: `Ok` means the PRIMARY received the data (backup is
    /// best-effort — its failure only marks dirty/disconnected for a later
    /// sync). `Err` means the primary did NOT receive it, even when the
    /// backup did: the caller must keep the in-memory delta pending and
    /// retry, because the primary is the read source of truth and returning
    /// `Ok` here would let the flush acknowledge (and clear) a delta whose
    /// data never reached the primary.
    /// Buffer one offline write for ordered replay to a MongoDB primary,
    /// coalescing absolute operations that supersede older queued work.
    pub(super) fn push_pending_primary(&mut self, op: PendingPrimaryWrite) -> bool {
        let date = op.date().to_string();
        match &op {
            PendingPrimaryWrite::Snapshot { .. } => {
                // A full snapshot already contains every component of this day.
                self.pending_primary.retain(|p| p.date() != date);
            }
            PendingPrimaryWrite::Counts { .. } => {
                self.pending_primary.retain(|p| {
                    p.date() != date
                        || !matches!(
                            p,
                            PendingPrimaryWrite::Counts { .. }
                                | PendingPrimaryWrite::Increment { .. }
                        )
                });
            }
            PendingPrimaryWrite::Summary { .. } => {
                // Keep earlier summaries: a Merge after an Overwrite (or a
                // later lower peak) must replay in order.
            }
            PendingPrimaryWrite::AppStats { .. } => {
                self.pending_primary.retain(|p| {
                    p.date() != date || !matches!(p, PendingPrimaryWrite::AppStats { .. })
                });
            }
            PendingPrimaryWrite::Increment { .. } | PendingPrimaryWrite::ImportAppStats { .. } => {}
        }
        self.pending_primary.push(op);
        // Callers must not acknowledge the write when its durable queue entry
        // could not be committed: a crash before the next persist would lose
        // the pending operation and leave the primary permanently behind.
        self.persist_sync_state_or_degrade(false)
    }

}
