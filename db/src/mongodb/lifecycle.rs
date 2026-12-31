use super::*;

/// Initial remote ping is capped independently of the user-configured driver
/// timeout so a black-holed host cannot block startup/flush for tens of secs.
pub(super) const INITIAL_PING_TIMEOUT: Duration = Duration::from_millis(800);

pub(super) const PROBE_PING_TIMEOUT: Duration = Duration::from_millis(1500);

impl MongoBackend {
    /// `data_dir` is where the stable device id is persisted for E2E backups.
    pub fn new(cfg: &MongoConfig, data_dir: Option<&std::path::Path>) -> Self {
        let uri = build_uri(cfg);
        tinfo!("mongodb", "URI: {}", redact_credentials(&uri));

        // Resolve E2E sync settings (passphrase + stable device id). A
        // whitespace-only passphrase is a configuration error, never a silent
        // downgrade to plaintext; runtime config loading rejects it earlier.
        // The vault key itself is derived once in `init_db` after the shared
        // vault salt is resolved. Failures here are unexpected invariants;
        // panicking is still safer than proceeding unencrypted.
        let sync = match cfg.sync.as_ref() {
            Some(s) => match s.validate_passphrase() {
                Ok(Some(passphrase)) => {
                    if !crypto::is_supported() {
                        panic!("sync.passphrase configured but E2E encryption is unavailable");
                    }
                    let device_id =
                        crypto::load_or_create_device_id(s.device_id.as_deref(), data_dir)
                            .unwrap_or_else(|e| panic!("E2E device identity unavailable: {e}"));
                    tinfo!("mongodb", "E2E sync enabled (device_id={})", device_id);
                    Some(SyncState {
                        passphrase: passphrase.to_string(),
                        device_id,
                        vault: OnceLock::new(),
                        legacy_key: OnceLock::new(),
                        vault_salt_path: data_dir.map(|d| d.join(VAULT_SALT_FILE)),
                        v3_only: AtomicBool::new(false),
                        v4_only: AtomicBool::new(false),
                    })
                }
                Ok(None) => None,
                Err(e) => panic!("invalid sync.passphrase: {e}"),
            },
            None => None,
        };

        let rt = Runtime::new().expect("Failed to create tokio runtime for MongoDB");

        let (client, client_error) =
            match rt.block_on(async { mongodb::Client::with_uri_str(&uri).await }) {
                Ok(c) => (Some(c), None),
                Err(e) => {
                    let err = format!("invalid MongoDB client URI: {e}");
                    twarn!("mongodb", "\n⚠ Failed to create MongoDB client: {err}");
                    twarn!(
                        "mongodb",
                        "Fix the MongoDB host/URI settings in config.json and restart FlowDesk."
                    );
                    (None, Some(err))
                }
            };

        let db_name = cfg.database.clone();
        let collection_name = cfg.collection.clone();
        Self {
            rt,
            client,
            client_error,
            db_name,
            collection_name,
            sync,
            initialized: AtomicBool::new(false),
        }
    }

    /// Resolve the parsed MongoDB client or the URI configuration error.
pub(super)     fn mongo_client(&self) -> Result<&mongodb::Client, String> {
        match self.client.as_ref() {
            Some(client) => Ok(client),
            None => Err(self
                .client_error
                .clone()
                .unwrap_or_else(|| "MongoDB client is unavailable".to_string())),
        }
    }

    /// Collection helpers are only reached after `ensure_ready` succeeded;
    /// a missing client here is a programming error, never a runtime state.
    pub(super) fn collection_client(&self) -> &mongodb::Client {
        self.client
            .as_ref()
            .expect("MongoDB client used before successful initialization")
    }

pub(super)     fn ping_with_timeout(&self, timeout: Duration) -> Result<(), String> {
        let client = self.mongo_client()?;
        let db = client.database(&self.db_name);
        self.rt.block_on(async {
            match tokio::time::timeout(timeout, db.run_command(doc! { "ping": 1 })).await {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(e)) => Err(format!("{e}")),
                Err(_) => Err(format!(
                    "MongoDB ping timed out after {}ms",
                    timeout.as_millis()
                )),
            }
        })
    }

pub(super)     fn ensure_initialized(&self) -> Result<(), String> {
        if let Err(err) = self.mongo_client() {
            return Err(err);
        }
        if self.initialized.load(Ordering::Acquire) {
            return Ok(());
        }
        self.init_db()?;
        self.initialized.store(true, Ordering::Release);
        Ok(())
    }

pub(super)     fn init_db(&self) -> Result<(), String> {
        tinfo!("mongodb", "Connecting to MongoDB...");
        let ping_result = self.ping_with_timeout(INITIAL_PING_TIMEOUT);
        match ping_result {
            Ok(_) => {
                tinfo!("mongodb", "Connection established.");
                // Merge legacy duplicate summary rows before the unique date
                // index is created, otherwise create_index would fail.
                if let Err(e) = self.cleanup_duplicate_summaries() {
                    twarn!("mongodb", "summary duplicate cleanup failed: {}", e);
                }
                self.ensure_indexes(self.sync.is_some());
                if self.sync.is_some() {
                    // Resolve the shared vault salt and derive/cache the v4
                    // key exactly once before any read/write can use it. A
                    // failure here fails closed (no plaintext fallback).
                    self.initialize_secure_vault()?;
                    // One-time: rewrite legacy v1/v2/v3 blobs into the v4
                    // vault-key envelope bound to each record's context, and
                    // seed `revision` for docs that predate it.
                    self.migrate_secure_blobs();
                    tinfo!("mongodb", "E2E secure collection initialized.");
                } else {
                    tinfo!("mongodb", "Database initialization complete.");
                }
                Ok(())
            }
            Err(e) => {
                twarn!("mongodb", "\n⚠ MongoDB connection failed:");
                twarn!("mongodb", "  {e}");
                twarn!("mongodb", "  \nPossible causes:");
                twarn!(
                    "mongodb",
                    "    • Network/firewall blocking Atlas (check your VPN/proxy)"
                );
                twarn!("mongodb", "    • IP not whitelisted in Atlas console");
                twarn!("mongodb", "    • Wrong credentials in config.json");
                twarn!(
                    "mongodb",
                    "  \nThe application will retry on each data save.\n"
                );
                Err(e)
            }
        }
    }

    /// Create the indexes required by summary/app/secure collections. Errors
    /// are logged explicitly per index instead of being silently discarded.
pub(super)     fn ensure_indexes(&self, secure: bool) {
        let db = self.collection_client().database(&self.db_name);
        for (collection_name, keys, unique) in
            required_index_specs(&self.collection_name, secure)
        {
            let collection = db.collection::<Document>(&collection_name);
            let index = mongodb::IndexModel::builder()
                .keys(keys)
                .options(
                    mongodb::options::IndexOptions::builder()
                        .unique(unique)
                        .build(),
                )
                .build();
            if let Err(e) = self
                .rt
                .block_on(async { collection.create_index(index).await })
            {
                twarn!(
                    "mongodb",
                    "create index on {} failed: {}",
                    collection_name,
                    e
                );
            }
        }
    }

    /// Merge legacy duplicate summary documents (same `date`) using per-field
    /// MAX and delete the extras so the unique date index can be created.
pub(super)     fn cleanup_duplicate_summaries(&self) -> Result<(), String> {
        let col = self.summary_collection();
        let entries: Vec<(ObjectId, String, u64, u64)> = self.rt.block_on(async {
            let mut cursor = col
                .find(doc! {})
                .sort(doc! { "date": 1i32, "_id": 1i32 })
                .await
                .map_err(|e| format!("find summaries for dedup: {e}"))?;
            let mut entries = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor summaries for dedup: {e}"))?
            {
                if let Some(id) = doc.id {
                    entries.push((id, doc.date, doc.peak_kps, doc.peak_cps));
                }
            }
            Ok::<_, String>(entries)
        })?;
        let (updated, duplicates) = merge_duplicate_summary_rows(entries);
        if duplicates.is_empty() {
            return Ok(());
        }
        self.rt.block_on(async {
            for (id, peak_kps, peak_cps) in updated {
                col.update_one(
                    doc! { "_id": id },
                    summary_replace_update((peak_kps, peak_cps)),
                )
                .await
                .map_err(|e| format!("update merged summary: {e}"))?;
            }
            col.delete_many(doc! { "_id": { "$in": duplicates } })
                .await
                .map_err(|e| format!("delete duplicate summaries: {e}"))?;
            Ok::<(), String>(())
        })
    }

pub(super)     fn raw_collection(&self) -> mongodb::Collection<Document> {
        self.collection_client()
            .database(&self.db_name)
            .collection(&self.collection_name)
    }

    /// Per-day peak-summary companion collection (always plaintext).
pub(super)     fn summary_collection(&self) -> mongodb::Collection<FlatSummary> {
        self.collection_client()
            .database(&self.db_name)
            .collection(&format!("{}_summary", self.collection_name))
    }

    /// Per-day, per-app companion collection (plaintext, non-secure mode only).
pub(super)     fn app_stats_collection(&self) -> mongodb::Collection<AppStatDoc> {
        self.collection_client()
            .database(&self.db_name)
            .collection(&format!("{}_app", self.collection_name))
    }

    /// Idempotency markers for Merge app-stats imports (plaintext mode).
pub(super)     fn applied_ops_collection(&self) -> mongodb::Collection<Document> {
        self.collection_client()
            .database(&self.db_name)
            .collection(&format!("{}_applied_ops", self.collection_name))
    }

    /// Delegate to the encrypted path when E2E sync is configured.
pub(super)     fn secure_ops(&self) -> Option<SecureOps<'_>> {
        self.sync.as_ref().map(|sync| SecureOps {
            sync,
            client: self.collection_client(),
            rt: &self.rt,
            db_name: &self.db_name,
            collection_name: &self.collection_name,
        })
    }
}
