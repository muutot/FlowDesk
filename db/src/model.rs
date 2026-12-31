use super::*;

/// Full-day record exchanged by backup/fallback synchronization. Using one
/// value keeps counts, peaks and app attribution grouped so a batch write can
/// replace a whole day without per-table drift.
#[derive(Clone, Debug, PartialEq)]
pub struct DayRow {
    pub date: String,
    pub counts: HashMap<String, u64>,
    pub peaks: (u64, u64),
    pub apps: HashMap<String, (u64, u64)>,
}

/// Failure returned by a backend JSON import. `remote` is true only when the
/// remote (MongoDB) side actually failed, so a local validation error never
/// extends the remote circuit breaker's backoff. `possibly_partial` is true
/// when the failure happened after some dates may already have been written,
/// so a Merge retry cannot safely re-run the whole stage.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportFailure {
    pub message: String,
    pub remote: bool,
    pub possibly_partial: bool,
}

impl ImportFailure {
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            remote: false,
            possibly_partial: false,
        }
    }

    pub fn remote(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            remote: true,
            possibly_partial: false,
        }
    }

    pub fn remote_partial(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            remote: true,
            possibly_partial: true,
        }
    }
}

impl From<String> for ImportFailure {
    fn from(message: String) -> Self {
        Self::local(message)
    }
}

impl std::fmt::Display for ImportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportFailure {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackendType {
    Sqlite,
    MongoDb,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ImportMode {
    Overwrite,
    Merge,
}

impl ImportMode {
    /// Parse the `mode` query parameter. Unknown values are rejected instead
    /// of silently defaulting to Overwrite (the destructive mode).
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "overwrite" => Ok(ImportMode::Overwrite),
            "merge" | "\u{53e0}\u{52a0}" => Ok(ImportMode::Merge),
            other => Err(format!(
                "Invalid import mode '{}', use 'overwrite' or 'merge'.",
                other
            )),
        }
    }
}

impl BackendType {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "mongodb" | "mongo" => Ok(BackendType::MongoDb),
            "sqlite" => Ok(BackendType::Sqlite),
            other => Err(format!("Invalid database backend '{}'", other)),
        }
    }
}

/// Persisted counters needed to seed today's in-memory base snapshot.
///
/// Loaded through [`Database::load_day_base_checked`]: a read failure must
/// abort initialization instead of silently yielding an empty base, because
/// the next full-day snapshot write would replace the stored day with only
/// the events recorded since startup.
#[derive(Debug, Default, Clone)]
pub struct DayBase {
    pub counts: HashMap<String, u64>,
    pub peaks: Option<(u64, u64)>,
    pub apps: HashMap<String, (u64, u64)>,
}
