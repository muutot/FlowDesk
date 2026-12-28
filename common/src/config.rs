use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SqliteConfig {
    pub path: String,
    #[serde(default = "default_sqlite_table")]
    pub table: String,
    #[serde(default)]
    pub backup: Option<BackupConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupConfig {
    #[serde(default = "default_backup_enable")]
    pub enable: bool,
    /// Target backend type for backup. Currently only "mongodb" is supported.
    #[serde(default = "default_backup_target")]
    pub target: String,
    /// Full sync all SQLite data to backup on startup.
    /// Required when switching to a new backup instance that already has data.
    #[serde(default)]
    pub sync_on_start: bool,
    #[serde(default)]
    pub sync_mode: FallbackSyncMode,
}

fn default_backup_enable() -> bool {
    true
}

fn default_backup_target() -> String {
    "mongodb".to_string()
}

fn default_sqlite_table() -> String {
    "daily_stats".to_string()
}

impl Default for SqliteConfig {
    fn default() -> Self {
        Self {
            path: "monitor.sqlite".to_string(),
            table: default_sqlite_table(),
            backup: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum FallbackSyncMode {
    #[serde(rename = "immediate")]
    #[default]
    Immediate,
    #[serde(rename = "tick")]
    Tick,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallbackConfig {
    #[serde(default = "default_fallback_enable")]
    pub enable: bool,
    #[serde(default)]
    pub sync_mode: FallbackSyncMode,
    #[serde(default = "default_fallback_path")]
    pub path: String,
    #[serde(default = "default_fallback_table")]
    pub table: String,
}

fn default_fallback_enable() -> bool {
    true
}

fn default_fallback_path() -> String {
    "fallback.sqlite".to_string()
}

fn default_fallback_table() -> String {
    "daily_stats".to_string()
}

impl Default for FallbackConfig {
    fn default() -> Self {
        Self {
            enable: true,
            sync_mode: FallbackSyncMode::default(),
            path: default_fallback_path(),
            table: default_fallback_table(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MongoConfig {
    #[serde(default = "default_mongo_protocol")]
    pub protocol: String,
    pub database: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default = "default_auth_source", rename = "authSource")]
    pub auth_source: String,
    #[serde(default = "default_ssl")]
    pub ssl: bool,
    #[serde(default, rename = "replicaSet")]
    pub replica_set: Option<String>,
    #[serde(default, rename = "appName")]
    pub app_name: Option<String>,
    #[serde(default)]
    pub hosts: Option<Vec<String>>,
    #[serde(default = "default_connect_timeout_ms", rename = "connectTimeoutMs")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_server_selection_timeout_ms", rename = "serverSelectionTimeoutMs")]
    pub server_selection_timeout_ms: u64,
    #[serde(default = "default_mongo_collection")]
    pub collection: String,
    #[serde(default)]
    pub fallback: Option<FallbackConfig>,
    /// End-to-end encryption + multi-device sync settings for the remote
    /// backup. When `sync.passphrase` is set, per-key and per-app data pushed
    /// to MongoDB is encrypted (AES-256-GCM) so those collections only store
    /// ciphertext. The daily peak summary (`{collection}_summary`:
    /// `peak_kps`/`peak_cps`) is still stored in plaintext.
    #[serde(default)]
    pub sync: Option<MongoSyncConfig>,
}

/// Per-device end-to-end encryption settings for the MongoDB backup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MongoSyncConfig {
    /// Passphrase used to derive the encryption key (PBKDF2). `null` or an
    /// empty string explicitly disables E2E encryption and stores plaintext on
    /// the server; a whitespace-only string is rejected as a configuration
    /// error instead of silently falling back to plaintext.
    #[serde(default)]
    pub passphrase: Option<String>,
    /// Stable per-device identifier used to isolate each machine's data inside
    /// a shared collection. Auto-generated and persisted to `.device_id` when
    /// omitted, so the same physical machine keeps the same id across runs.
    #[serde(default)]
    pub device_id: Option<String>,
}

impl MongoSyncConfig {
    /// Validate `passphrase` and return the effective passphrase.
    ///
    /// `None` and `""` keep the explicit plaintext semantics; a non-empty
    /// string containing only whitespace is an error rather than a silent
    /// downgrade to plaintext; any other string enables E2E encryption.
    pub fn validate_passphrase(&self) -> Result<Option<&str>, String> {
        match self.passphrase.as_deref() {
            None => Ok(None),
            Some("") => Ok(None),
            Some(passphrase) if passphrase.trim().is_empty() => Err(
                "sync.passphrase 不能只包含空白字符；留空(空字符串或 null)才表示明文存储".into(),
            ),
            Some(passphrase) => Ok(Some(passphrase)),
        }
    }
}

fn default_mongo_collection() -> String {
    "daily_stats".to_string()
}

fn default_mongo_protocol() -> String {
    "mongodb".to_string()
}

fn default_auth_source() -> String {
    "admin".to_string()
}

fn default_ssl() -> bool {
    true
}

fn default_connect_timeout_ms() -> u64 {
    3000
}

fn default_server_selection_timeout_ms() -> u64 {
    5000
}

impl Default for MongoConfig {
    fn default() -> Self {
        Self {
            protocol: default_mongo_protocol(),
            database: "input_core".to_string(),
            username: None,
            password: None,
            auth_source: default_auth_source(),
            ssl: default_ssl(),
            replica_set: None,
            app_name: None,
            hosts: None,
            connect_timeout_ms: default_connect_timeout_ms(),
            server_selection_timeout_ms: default_server_selection_timeout_ms(),
            collection: default_mongo_collection(),
            fallback: None,
            sync: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DatabaseConfig {
    pub backend: String,
    pub sqlite: SqliteConfig,
    pub mongodb: MongoConfig,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            backend: "sqlite".to_string(),
            sqlite: SqliteConfig::default(),
            mongodb: MongoConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync_cfg(passphrase: Option<&str>) -> MongoSyncConfig {
        MongoSyncConfig {
            passphrase: passphrase.map(str::to_string),
            device_id: None,
        }
    }

    #[test]
    fn whitespace_only_passphrase_is_rejected_but_empty_stays_plaintext() {
        let err = sync_cfg(Some("   ")).validate_passphrase().unwrap_err();
        assert!(err.contains("空白"), "{err}");
        let err = sync_cfg(Some("\t\n ")).validate_passphrase().unwrap_err();
        assert!(err.contains("空白"), "{err}");

        assert_eq!(sync_cfg(None).validate_passphrase().unwrap(), None);
        assert_eq!(sync_cfg(Some("")).validate_passphrase().unwrap(), None);
        // Surrounding whitespace around real characters is kept verbatim.
        assert_eq!(
            sync_cfg(Some("secret"))
                .validate_passphrase()
                .unwrap(),
            Some("secret")
        );
        assert_eq!(
            sync_cfg(Some(" secret "))
                .validate_passphrase()
                .unwrap(),
            Some(" secret ")
        );
    }
}
