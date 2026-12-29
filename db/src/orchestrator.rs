use super::*;

pub(super) mod health;
pub(super) mod journal;
pub(super) mod write;
pub(super) mod read;
pub(super) mod sync;
pub(super) mod transfer;

#[allow(unused_imports)]
use health::*;
#[allow(unused_imports)]
use journal::*;
#[allow(unused_imports)]
use write::*;
#[allow(unused_imports)]
use read::*;
#[allow(unused_imports)]
use sync::*;
#[allow(unused_imports)]
use transfer::*;

impl Database {
    pub(super) fn backend_name(kind: BackendType) -> &'static str {
        match kind {
            BackendType::Sqlite => "sqlite",
            BackendType::MongoDb => "mongodb",
        }
    }

    pub(crate) fn with_backends(
        inner: Box<dyn DatabaseBackend>,
        fallback: Option<Box<dyn DatabaseBackend>>,
        data_dir: Option<&Path>,
    ) -> Self {
        let mut db = Database {
            inner,
            fallback,
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: data_dir.map(|dir| dir.join("sync_journal.json")),
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        if let Err(err) = db.load_sync_journal() {
            db.journal_error = Some(err);
        }
        db
    }

}

impl Database {
    pub(super) fn primary_is_remote(&self) -> bool {
        self.inner.backend_type() == BackendType::MongoDb
    }

    pub(super) fn backup_is_remote(&self) -> bool {
        self.inner.backend_type() == BackendType::Sqlite
            && self
                .fallback
                .as_ref()
                .is_some_and(|fb| fb.backend_type() == BackendType::MongoDb)
    }

    pub fn new_sqlite(
        cfg: &SqliteConfig,
        mongo_cfg: Option<&MongoConfig>,
        data_dir: Option<&Path>,
    ) -> Self {
        let fallback = cfg
            .backup
            .as_ref()
            .filter(|b| b.enable)
            .and_then(|b| match b.target.to_lowercase().as_str() {
                "mongodb" => mongo_cfg.map(|mc| {
                    let backend: Box<dyn DatabaseBackend> =
                        Box::new(MongoBackend::new(mc, data_dir));
                    Some(backend)
                }),
                other => {
                    twarn!(
                        "database",
                        "Unsupported backup target '{}', skipping backup",
                        other
                    );
                    None
                }
            })
            .flatten();
        Self::with_backends(Box::new(SqliteBackend::new(cfg)), fallback, data_dir)
    }

    pub(super) fn new_mongodb_with_fallback(
        mongo_cfg: &MongoConfig,
        fallback_cfg: Option<&FallbackConfig>,
        data_dir: Option<&Path>,
    ) -> Self {
        let backend = Box::new(MongoBackend::new(mongo_cfg, data_dir));
        let fallback = fallback_cfg.filter(|f| f.enable).map(|f| {
            let sqlite_cfg = SqliteConfig {
                path: f.path.clone(),
                table: f.table.clone(),
                backup: None,
            };
            let fb: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&sqlite_cfg));
            fb
        });
        Self::with_backends(backend, fallback, data_dir)
    }

    pub fn connect(
        db_cfg: &DatabaseConfig,
        data_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut db = match BackendType::from_str(&db_cfg.backend)? {
            BackendType::Sqlite => {
                Self::new_sqlite(&db_cfg.sqlite, Some(&db_cfg.mongodb), data_dir)
            }
            BackendType::MongoDb => Self::new_mongodb_with_fallback(
                &db_cfg.mongodb,
                db_cfg.mongodb.fallback.as_ref(),
                data_dir,
            ),
        };
        if let Some(err) = db.journal_error.take() {
            return Err(err);
        }
        db.maybe_initial_sync(db_cfg);
        db.reconcile_persisted_sync();
        Ok(db)
    }

    #[cfg(test)]
    pub(crate) fn connect_with_backends_for_test(
        inner: Box<dyn DatabaseBackend>,
        fallback: Option<Box<dyn DatabaseBackend>>,
        data_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut db = Self::with_backends(inner, fallback, data_dir);
        if let Some(err) = db.journal_error.take() {
            return Err(err);
        }
        db.reconcile_persisted_sync();
        Ok(db)
    }

}

impl Database {
    pub fn new(db_file: &str) -> Self {
        Self::new_sqlite(
            &SqliteConfig {
                path: db_file.to_string(),
                table: "daily_stats".to_string(),
                backup: None,
            },
            None,
            None,
        )
    }

}
